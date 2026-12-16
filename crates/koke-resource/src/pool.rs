// SPDX-License-Identifier: GPL-3.0-or-later
//! Reuse of expensive items (GPU images) by size class, release by time, under a budget
//! (ADR-005, M4 addendum 1; m4-plan 3 の 19).
//!
//! The pool knows no GPU: a [`PoolAllocator`] makes the items, says what they really cost
//! and counts them in the census as their holder changes. A [`Lease`] hands one item out;
//! dropping it only queues the item's return, which waits for the GPU to finish its last
//! use. [`SizeClassPool::maintain`] takes completed returns in as idle and releases idle
//! items unused for [`IDLE_LIFETIME`].
//!
//! ```
//! use std::time::Duration;
//! use koke_resource::pool::{Holding, PoolAllocator, PoolKey, SizeClassPool};
//! use koke_resource::retire::GpuPoint;
//! use koke_time::MonoTime;
//!
//! struct Bytes;
//! impl PoolAllocator for Bytes {
//!     type Desc = ();
//!     type Item = Vec<u8>;
//!     type Purpose = ();
//!     type Error = std::convert::Infallible;
//!     fn bytes(&self, key: &PoolKey<()>) -> Result<u64, Self::Error> {
//!         Ok(u64::from(key.width()) * u64::from(key.height()))
//!     }
//!     fn allocate(&mut self, key: &PoolKey<()>) -> Result<Vec<u8>, Self::Error> {
//!         Ok(vec![0; (key.width() * key.height()) as usize])
//!     }
//!     fn count_as(_: &mut Vec<u8>, _: Holding<()>) {}
//! }
//!
//! let mut pool = SizeClassPool::new(Bytes, 1 << 20);
//! let mut lease = pool.lease(100, 30, (), ()).unwrap();
//! assert_eq!((lease.key().width(), lease.key().height()), (128, 64));
//! lease.used_by(GpuPoint::new(7));
//! drop(lease);
//! let t0 = MonoTime::ORIGIN;
//! pool.maintain(t0, GpuPoint::new(7));
//! assert_eq!(pool.stats().idle.count, 1);
//! pool.maintain(t0.checked_add(Duration::from_secs(2)).unwrap(), GpuPoint::new(7));
//! assert_eq!(pool.stats().idle.count, 0);
//! ```

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::rc::Rc;
use std::time::Duration;

use koke_time::MonoTime;

use crate::census::Tally;
use crate::retire::GpuPoint;

/// Sizes up to this many pixels are rounded up to a multiple of [`FINE_QUANTUM`].
pub const COARSE_ABOVE: u32 = 1024;
/// The size class step up to [`COARSE_ABOVE`] pixels.
pub const FINE_QUANTUM: u32 = 64;
/// The size class step above [`COARSE_ABOVE`] pixels.
pub const COARSE_QUANTUM: u32 = 256;
/// How long an idle item waits for reuse before [`SizeClassPool::maintain`] releases it.
pub const IDLE_LIFETIME: Duration = Duration::from_secs(2);
/// How often the application calls [`SizeClassPool::maintain`] while idle.
pub const MAINTAIN_INTERVAL: Duration = Duration::from_secs(1);

/// The size class of an extent in pixels: rounded up to a multiple of [`FINE_QUANTUM`] up to
/// [`COARSE_ABOVE`], of [`COARSE_QUANTUM`] above it. `None` for 0 or past `u32`.
pub fn size_class(px: u32) -> Option<u32> {
    if px == 0 {
        return None;
    }
    let quantum = if px > COARSE_ABOVE {
        COARSE_QUANTUM
    } else {
        FINE_QUANTUM
    };
    px.checked_next_multiple_of(quantum)
}

/// What items are pooled by: the size class and the allocator's description of the rest
/// (format, usage, levels). Items of different keys are never exchanged.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PoolKey<D> {
    width: u32,
    height: u32,
    desc: D,
}

impl<D> PoolKey<D> {
    /// The class width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The class height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The allocator's description.
    pub fn desc(&self) -> &D {
        &self.desc
    }
}

/// Who holds a pooled item, for the census.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holding<P> {
    /// Leased out, for this purpose.
    Leased(P),
    /// Returned, waiting for the GPU's last use of it.
    Returning,
    /// In the pool, free for reuse.
    Idle,
}

/// Makes and describes the items of a [`SizeClassPool`].
pub trait PoolAllocator {
    /// The part of a key beyond the size.
    type Desc: Clone + Ord + Debug;
    /// A pooled item. Dropping it releases it.
    type Item;
    /// What a lease is for, as the census counts it.
    type Purpose: Copy + Debug;
    /// Why an item could not be made.
    type Error: std::error::Error + 'static;

    /// What an item of `key` really costs (its memory requirement, with the class's slack).
    fn bytes(&self, key: &PoolKey<Self::Desc>) -> Result<u64, Self::Error>;

    /// Makes an item of `key`.
    fn allocate(&mut self, key: &PoolKey<Self::Desc>) -> Result<Self::Item, Self::Error>;

    /// Counts `item` in the census as `holding` from now on.
    fn count_as(item: &mut Self::Item, holding: Holding<Self::Purpose>);
}

/// Why a lease failed.
#[derive(Debug, thiserror::Error)]
pub enum PoolError<E: std::error::Error + 'static> {
    /// A width or height of 0, or one whose size class is past `u32`.
    #[error("no size class for {width}x{height}")]
    BadSize {
        /// The width asked for.
        width: u32,
        /// The height asked for.
        height: u32,
    },
    /// The new item would take the pool over its budget even with every idle item released.
    /// The caller falls back to a simpler form of its effect.
    #[error("{needed} bytes over the pool's budget of {budget} ({in_use} in use)")]
    OverBudget {
        /// The new item's bytes.
        needed: u64,
        /// The budget.
        budget: u64,
        /// The bytes leased and returning.
        in_use: u64,
    },
    /// The allocator failed.
    #[error("allocation failed")]
    Allocator(#[source] E),
}

/// Why the pool released its idle items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimReason {
    /// Every output is off (DPMS).
    DpmsOff,
    /// The session left its VT.
    VtLeave,
    /// An output stayed hidden.
    HiddenOutput,
    /// The system suspends.
    Suspend,
    /// Device memory is short.
    MemoryPressure,
}

/// The pool's items by holder, with their real bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PoolStats {
    /// Leased out.
    pub leased: Tally,
    /// Returned, waiting for the GPU.
    pub returning: Tally,
    /// Free for reuse.
    pub idle: Tally,
    /// The budget all three stay within (see [`SizeClassPool`] for a lowered one).
    pub budget: u64,
    /// The last trim's reason.
    pub last_trim: Option<TrimReason>,
}

/// Items reused by size class, released after [`IDLE_LIFETIME`] unused, within a budget.
///
/// The budget counts leased, returning and idle items at their real bytes; it always holds,
/// except after [`set_budget`](Self::set_budget) lowers it below the leased and returning
/// items, until they come back. While over it the pool holds no idle item and leases fail.
pub struct SizeClassPool<A: PoolAllocator> {
    allocator: A,
    budget: u64,
    /// Free items by key, the one returned last at the end.
    idle: BTreeMap<PoolKey<A::Desc>, Vec<Idle<A::Item>>>,
    idle_tally: Tally,
    last_trim: Option<TrimReason>,
    shared: Rc<RefCell<Shared<A>>>,
}

/// What the pool shares with its leases: a dropped lease queues its return here.
struct Shared<A: PoolAllocator> {
    leased: Tally,
    returning: Vec<Returning<A>>,
    returning_tally: Tally,
}

struct Returning<A: PoolAllocator> {
    key: PoolKey<A::Desc>,
    item: A::Item,
    bytes: u64,
    last_use: GpuPoint,
    /// A trim came while the GPU used it: released, not kept, once done.
    release: bool,
}

struct Idle<I> {
    item: I,
    bytes: u64,
    since: MonoTime,
}

fn plus(tally: Tally, bytes: u64) -> Tally {
    Tally {
        count: tally.count.checked_add(1).expect("pool count overflow"),
        bytes: tally.bytes.checked_add(bytes).expect("pool bytes overflow"),
    }
}

fn minus(tally: Tally, bytes: u64) -> Tally {
    Tally {
        count: tally.count.checked_sub(1).expect("pool count underflow"),
        bytes: tally
            .bytes
            .checked_sub(bytes)
            .expect("pool bytes underflow"),
    }
}

impl<A: PoolAllocator> SizeClassPool<A> {
    /// An empty pool of `allocator`'s items within `budget` bytes.
    pub fn new(allocator: A, budget: u64) -> Self {
        SizeClassPool {
            allocator,
            budget,
            idle: BTreeMap::new(),
            idle_tally: Tally::default(),
            last_trim: None,
            shared: Rc::new(RefCell::new(Shared {
                leased: Tally::default(),
                returning: Vec::new(),
                returning_tally: Tally::default(),
            })),
        }
    }

    /// An item of at least `width`×`height` and `desc`, leased for `purpose`: the idle item
    /// of its key returned last, or a new one. To stay within the budget, idle items are
    /// released oldest first.
    pub fn lease(
        &mut self,
        width: u32,
        height: u32,
        desc: A::Desc,
        purpose: A::Purpose,
    ) -> Result<Lease<A>, PoolError<A::Error>> {
        let (Some(class_w), Some(class_h)) = (size_class(width), size_class(height)) else {
            return Err(PoolError::BadSize { width, height });
        };
        let key = PoolKey {
            width: class_w,
            height: class_h,
            desc,
        };
        let (mut item, bytes) = match self.take_idle(&key) {
            Some(idle) => idle,
            None => {
                let bytes = self.allocator.bytes(&key).map_err(PoolError::Allocator)?;
                self.make_room(bytes)?;
                let item = self
                    .allocator
                    .allocate(&key)
                    .map_err(PoolError::Allocator)?;
                (item, bytes)
            }
        };
        A::count_as(&mut item, Holding::Leased(purpose));
        let mut shared = self.shared.borrow_mut();
        shared.leased = plus(shared.leased, bytes);
        drop(shared);
        Ok(Lease {
            item: Some(item),
            key,
            bytes,
            last_use: GpuPoint::ZERO,
            shared: Rc::clone(&self.shared),
        })
    }

    /// Takes in the returns whose last use is at or before `completed` (as idle, or released
    /// after a trim), and releases idle items unused since `now − IDLE_LIFETIME` or earlier,
    /// then, oldest first, those over the budget (one lowered while items were leased or
    /// returning holds once they are back).
    pub fn maintain(&mut self, now: MonoTime, completed: GpuPoint) {
        let mut released = Vec::new();
        let done: Vec<Returning<A>> = {
            let mut shared = self.shared.borrow_mut();
            let done: Vec<_> = shared
                .returning
                .extract_if(.., |r| r.last_use <= completed)
                .collect();
            for r in &done {
                shared.returning_tally = minus(shared.returning_tally, r.bytes);
            }
            done
        };
        for mut r in done {
            if r.release {
                released.push(r.item);
            } else {
                A::count_as(&mut r.item, Holding::Idle);
                self.idle_tally = plus(self.idle_tally, r.bytes);
                self.idle.entry(r.key).or_default().push(Idle {
                    item: r.item,
                    bytes: r.bytes,
                    since: now,
                });
            }
        }
        for stack in self.idle.values_mut() {
            for idle in stack.extract_if(.., |idle| {
                now.saturating_duration_since(idle.since) >= IDLE_LIFETIME
            }) {
                self.idle_tally = minus(self.idle_tally, idle.bytes);
                released.push(idle.item);
            }
        }
        self.idle.retain(|_, stack| !stack.is_empty());
        while self.total() > self.budget && self.release_oldest_idle() {}
        drop(released);
    }

    /// Releases every idle item now, and every returning one once the GPU is done with it.
    pub fn trim(&mut self, reason: TrimReason) {
        self.last_trim = Some(reason);
        let released = std::mem::take(&mut self.idle);
        self.idle_tally = Tally::default();
        for r in &mut self.shared.borrow_mut().returning {
            r.release = true;
        }
        drop(released);
    }

    /// Sets the budget; idle items are released oldest first to come within it. Leased and
    /// returning items stay: the pool may be over it until they come back
    /// ([`maintain`](Self::maintain)), and leases fail meanwhile.
    pub fn set_budget(&mut self, budget: u64) {
        self.budget = budget;
        while self.total() > self.budget && self.release_oldest_idle() {}
    }

    /// The items by holder.
    pub fn stats(&self) -> PoolStats {
        let shared = self.shared.borrow();
        PoolStats {
            leased: shared.leased,
            returning: shared.returning_tally,
            idle: self.idle_tally,
            budget: self.budget,
            last_trim: self.last_trim,
        }
    }

    /// The idle item of `key` returned last, with its bytes.
    fn take_idle(&mut self, key: &PoolKey<A::Desc>) -> Option<(A::Item, u64)> {
        let stack = self.idle.get_mut(key)?;
        let idle = stack.pop()?;
        if stack.is_empty() {
            self.idle.remove(key);
        }
        self.idle_tally = minus(self.idle_tally, idle.bytes);
        Some((idle.item, idle.bytes))
    }

    /// Releases idle items, oldest first, until `bytes` more fit in the budget. When even
    /// releasing every idle item would not make room, releases none.
    fn make_room(&mut self, bytes: u64) -> Result<(), PoolError<A::Error>> {
        let budget = self.budget;
        let fits = |total: u64| total.checked_add(bytes).is_some_and(|t| t <= budget);
        let in_use = self.total() - self.idle_tally.bytes;
        if !fits(in_use) {
            return Err(PoolError::OverBudget {
                needed: bytes,
                budget,
                in_use,
            });
        }
        while !fits(self.total()) && self.release_oldest_idle() {}
        Ok(())
    }

    /// Releases the idle item that has waited longest; false if there is none.
    fn release_oldest_idle(&mut self) -> bool {
        let oldest = self
            .idle
            .iter()
            .filter_map(|(key, stack)| stack.first().map(|idle| (idle.since, key)))
            .min_by_key(|&(since, _)| since)
            .map(|(_, key)| key.clone());
        let Some(key) = oldest else {
            return false;
        };
        let stack = self
            .idle
            .get_mut(&key)
            .expect("the oldest key is in the map");
        let idle = stack.remove(0);
        if stack.is_empty() {
            self.idle.remove(&key);
        }
        self.idle_tally = minus(self.idle_tally, idle.bytes);
        drop(idle.item);
        true
    }

    /// The bytes leased, returning and idle.
    fn total(&self) -> u64 {
        let shared = self.shared.borrow();
        shared.leased.bytes + shared.returning_tally.bytes + self.idle_tally.bytes
    }

    /// The allocator.
    pub fn allocator(&self) -> &A {
        &self.allocator
    }
}

/// One leased item. Dropping it queues the item's return to its pool.
pub struct Lease<A: PoolAllocator> {
    item: Option<A::Item>,
    key: PoolKey<A::Desc>,
    bytes: u64,
    last_use: GpuPoint,
    shared: Rc<RefCell<Shared<A>>>,
}

impl<A: PoolAllocator> Lease<A> {
    /// The item.
    pub fn get(&self) -> &A::Item {
        self.item
            .as_ref()
            .expect("a lease holds its item until dropped")
    }

    /// The item, mutably.
    pub fn get_mut(&mut self) -> &mut A::Item {
        self.item
            .as_mut()
            .expect("a lease holds its item until dropped")
    }

    /// The item's key (its size class).
    pub fn key(&self) -> &PoolKey<A::Desc> {
        &self.key
    }

    /// What the item really costs.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The submission at `point` uses the item: its return waits for that point.
    pub fn used_by(&mut self, point: GpuPoint) {
        self.last_use = self.last_use.max(point);
    }
}

impl<A: PoolAllocator> Drop for Lease<A> {
    fn drop(&mut self) {
        let Some(mut item) = self.item.take() else {
            return;
        };
        A::count_as(&mut item, Holding::Returning);
        let mut shared = self.shared.borrow_mut();
        shared.leased = minus(shared.leased, self.bytes);
        shared.returning_tally = plus(shared.returning_tally, self.bytes);
        shared.returning.push(Returning {
            key: self.key.clone(),
            item,
            bytes: self.bytes,
            last_use: self.last_use,
            release: false,
        });
    }
}

impl<A: PoolAllocator> Debug for Lease<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lease")
            .field("key", &self.key)
            .field("bytes", &self.bytes)
            .field("last_use", &self.last_use)
            .finish()
    }
}

impl<A: PoolAllocator> Debug for SizeClassPool<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SizeClassPool")
            .field("stats", &self.stats())
            .finish()
    }
}
