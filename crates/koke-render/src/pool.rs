// SPDX-License-Identifier: GPL-3.0-or-later
//! The renderer generation's pool of offscreen images (layers and snapshots; ADR-005's M4
//! addendum): koke-resource's [`SizeClassPool`] over the renderer's FP16 images, and the
//! leases the renderer keeps until nothing but the pool holds their image (a pending draw or
//! a frame may still hold a texture its lessee gave back).

use koke_geom::Size;
use koke_gpu::{
    ContractError, GpuDevice, GpuError, ImageDesc, ImageFormat, ImageUsage, MemoryCategory,
};
use koke_resource::pool::{
    Holding, Lease, PoolAllocator, PoolError, PoolKey, SizeClassPool, TrimReason,
};
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use crate::texture::Texture;

/// What an offscreen image is leased as.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OffscreenKind {
    /// A layer: a window's surface tree or a composition of layers, drawn after the uploads
    /// of the submission that records it.
    Layer,
    /// A snapshot: old contents kept past the commit that replaces them (a closing window's
    /// ghost, a resize's old contents).
    Snapshot,
    /// A thumbnail: a copy of layers with the whole mip chain of its image, drawn after the
    /// layers of the submission that records it, then its levels below the first filled
    /// from it (an overview's windows drawn small: m4-plan E9, E13). Counted as a layer.
    Thumbnail,
}

/// The census category of a pool image held as `holding`.
pub(crate) fn category(holding: Holding<OffscreenKind>) -> MemoryCategory {
    match holding {
        Holding::Leased(OffscreenKind::Layer | OffscreenKind::Thumbnail) => MemoryCategory::Layer,
        Holding::Leased(OffscreenKind::Snapshot) => MemoryCategory::Snapshot,
        Holding::Returning => MemoryCategory::PoolReturning,
        Holding::Idle => MemoryCategory::PoolIdle,
    }
}

/// What the renderer pools its offscreen images by besides their size class.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct OffscreenDesc {
    format: ImageFormat,
    usage: ImageUsage,
    /// The image has a mip chain of [`THUMBNAIL_LEVELS`] levels at most.
    mipmapped: bool,
}

/// The most levels a thumbnail's mip chain has: down to an eighth of its size, as small as
/// an overview draws it (m4-plan E9, E13: a thumbnail is half its window, and expo's tiles
/// show a 4x3 grid's windows at about a quarter); fewer levels take fewer blits to fill.
pub(crate) const THUMBNAIL_LEVELS: u32 = 4;

impl OffscreenDesc {
    /// Layers and snapshots: FP16 and premultiplied, sampled by frames, drawn whole by
    /// offscreen passes, copied out by readbacks and captures.
    pub(crate) const FP16: Self = Self {
        format: ImageFormat::Rgba16Float,
        usage: ImageUsage {
            sampled: true,
            render_target: true,
            upload_dst: false,
            copy_src: true,
        },
        mipmapped: false,
    };

    /// Thumbnails: as [`Self::FP16`], with a mip chain (of [`THUMBNAIL_LEVELS`] levels at
    /// most), which the blits that fill its levels read from and write to.
    pub(crate) const FP16_MIPMAPPED: Self = Self {
        format: ImageFormat::Rgba16Float,
        usage: ImageUsage {
            sampled: true,
            render_target: true,
            upload_dst: true,
            copy_src: true,
        },
        mipmapped: true,
    };

    /// What images `kind` is leased of.
    pub(crate) fn of(kind: OffscreenKind) -> Self {
        match kind {
            OffscreenKind::Layer | OffscreenKind::Snapshot => Self::FP16,
            OffscreenKind::Thumbnail => Self::FP16_MIPMAPPED,
        }
    }

    /// The image of a size class of `width`x`height`: one level, or if mipmapped the chain
    /// of its size (`⌊log2(max(width, height))⌋ + 1` levels), [`THUMBNAIL_LEVELS`] at most;
    /// counted as a new pool image until the pool counts it by its holder.
    fn image(self, width: u32, height: u32) -> ImageDesc {
        let mip_levels = if self.mipmapped {
            (u32::BITS - width.max(height).max(1).leading_zeros()).min(THUMBNAIL_LEVELS)
        } else {
            1
        };
        ImageDesc {
            width,
            height,
            format: self.format,
            usage: self.usage,
            opaque: false,
            category: MemoryCategory::PoolIdle,
            mip_levels,
        }
    }
}

/// Makes the renderer's offscreen images on its device.
#[derive(Debug)]
pub(crate) struct OffscreenImages {
    gpu: GpuDevice,
}

impl OffscreenImages {
    /// Images of `gpu`.
    pub(crate) fn new(gpu: GpuDevice) -> Self {
        Self { gpu }
    }
}

impl PoolAllocator for OffscreenImages {
    type Desc = OffscreenDesc;
    type Item = Texture;
    type Purpose = OffscreenKind;
    type Error = GpuError;

    fn bytes(&self, key: &PoolKey<OffscreenDesc>) -> Result<u64, GpuError> {
        self.gpu
            .image_bytes(&key.desc().image(key.width(), key.height()))
    }

    fn allocate(&mut self, key: &PoolKey<OffscreenDesc>) -> Result<Texture, GpuError> {
        let size = Size::new(
            i32::try_from(key.width()).map_err(|_| too_large())?,
            i32::try_from(key.height()).map_err(|_| too_large())?,
        )
        .map_err(|_| too_large())?;
        let image = self
            .gpu
            .create_image(&key.desc().image(key.width(), key.height()))?;
        Ok(Texture::offscreen(image, size))
    }

    fn count_as(item: &mut Texture, holding: Holding<OffscreenKind>) {
        if let Some(image) = item.offscreen_image() {
            image.count_as(category(holding));
        }
        // A lease starts with undefined pixels, whatever the image held for its last lessee.
        if matches!(holding, Holding::Leased(_)) {
            item.forget_contents();
        }
    }
}

fn too_large() -> GpuError {
    ContractError::OutOfBounds {
        what: "offscreen image size",
    }
    .into()
}

/// A pool item that others may hold too: a texture that pending draws and frames clone.
pub(crate) trait SharedItem {
    /// True if both are the same item.
    fn same(&self, other: &Self) -> bool;
    /// True if no clone of it exists but this one.
    fn is_unshared(&self) -> bool;
    /// The point of the last submission that used it.
    fn last_use(&self) -> GpuPoint;
}

impl SharedItem for Texture {
    fn same(&self, other: &Self) -> bool {
        Texture::same(self, other)
    }

    fn is_unshared(&self) -> bool {
        Texture::is_unshared(self)
    }

    fn last_use(&self) -> GpuPoint {
        self.offscreen_image()
            .map_or(GpuPoint::ZERO, koke_gpu::Image::last_use)
    }
}

/// How many images the pool holds that are not leased.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct OffscreenStats {
    /// Given back, not idle yet.
    pub returning: usize,
    /// Idle, for reuse.
    pub idle: usize,
}

/// The bytes of the pool's images that a new lease must fit beside, and its budget.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct OffscreenUse {
    /// The real bytes of the images leased and of those returning (given back, held or
    /// waiting for their last use): an idle image is let go to make room, these are not.
    pub in_use: u64,
    /// The budget the pool's images stay within.
    pub budget: u64,
}

/// A [`SizeClassPool`] whose lessees get clones of the items: the pool keeps each lease
/// until its lessee has given its item back (or dropped it) and nothing else holds the item;
/// the lease then goes back with the item's last use, which its return waits for.
pub(crate) struct OffscreenPool<A: PoolAllocator> {
    pool: SizeClassPool<A>,
    leases: Vec<Kept<A>>,
    /// The returns the maintenances took in since [`Self::take_returned`] last told them.
    returned: usize,
}

struct Kept<A: PoolAllocator> {
    lease: Lease<A>,
    given_back: bool,
}

impl<A> OffscreenPool<A>
where
    A: PoolAllocator,
    A::Item: SharedItem + Clone,
{
    /// An empty pool of `allocator`'s items within `budget` bytes.
    pub(crate) fn new(allocator: A, budget: u64) -> Self {
        Self {
            pool: SizeClassPool::new(allocator, budget),
            leases: Vec::new(),
            returned: 0,
        }
    }

    /// An item of at least `width`×`height` and `desc`, leased for `purpose`: the idle item
    /// of its key that came back last, or a new one within the budget.
    pub(crate) fn lease(
        &mut self,
        width: u32,
        height: u32,
        desc: A::Desc,
        purpose: A::Purpose,
    ) -> Result<A::Item, PoolError<A::Error>> {
        let lease = self.pool.lease(width, height, desc, purpose)?;
        let item = lease.get().clone();
        self.leases.push(Kept {
            lease,
            given_back: false,
        });
        Ok(item)
    }

    /// Takes `item` back from its lessee, counted as returning from now on: its lease goes
    /// back to the pool once nothing else holds the item ([`maintain`](Self::maintain)).
    /// False (and `item` dropped) for an item that is none of this pool's leases.
    pub(crate) fn give_back(&mut self, item: A::Item) -> bool {
        let Some(kept) = self.leases.iter_mut().find(|k| k.lease.get().same(&item)) else {
            return false;
        };
        if !kept.given_back {
            kept.given_back = true;
            A::count_as(kept.lease.get_mut(), Holding::Returning);
        }
        true
    }

    /// At `now`, with the device's submissions completed up to `completed`: the leases whose
    /// item nothing but the pool holds go back with its last use, the returns whose last
    /// use completed become idle (or are let go after a trim: [`Self::take_returned`] counts
    /// them), and the items idle for two seconds are let go, then idle items oldest first
    /// while over the budget.
    pub(crate) fn maintain(&mut self, now: MonoTime, completed: GpuPoint) {
        let (free, held): (Vec<_>, Vec<_>) = std::mem::take(&mut self.leases)
            .into_iter()
            .partition(|k| k.lease.get().is_unshared());
        self.leases = held;
        for Kept { mut lease, .. } in free {
            let last_use = lease.get().last_use();
            lease.used_by(last_use);
        }
        // The pool's maintenance only takes returns in: what its returning count lost is
        // what it took in, whatever the leases above just queued.
        let returning = self.pool.stats().returning.count;
        self.pool.maintain(now, completed);
        let taken = returning.saturating_sub(self.pool.stats().returning.count);
        let taken = usize::try_from(taken).unwrap_or(usize::MAX);
        self.returned = self.returned.saturating_add(taken);
    }

    /// How many returns the maintenances took in since the last call (W7C-R3-2 of the m8
    /// review): the room that came back, counted whatever new returns came with it.
    pub(crate) fn take_returned(&mut self) -> usize {
        std::mem::take(&mut self.returned)
    }

    /// Lets go of every idle item now, and of every returning one once its last use
    /// completes.
    pub(crate) fn trim(&mut self, reason: TrimReason) {
        self.pool.trim(reason);
    }

    /// Sets the budget; idle items are let go oldest first to come within it, the others
    /// once they are back ([`SizeClassPool::set_budget`]).
    pub(crate) fn set_budget(&mut self, bytes: u64) {
        self.pool.set_budget(bytes);
    }

    /// How many items are returning (given back, held or waiting for their last use) and
    /// idle.
    pub(crate) fn stats(&self) -> OffscreenStats {
        let pool = self.pool.stats();
        let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
        let given_back = self.leases.iter().filter(|k| k.given_back).count();
        OffscreenStats {
            returning: given_back.saturating_add(count(pool.returning.count)),
            idle: count(pool.idle.count),
        }
    }

    /// The bytes leased and returning, and the budget.
    pub(crate) fn usage(&self) -> OffscreenUse {
        let pool = self.pool.stats();
        OffscreenUse {
            in_use: pool.leased.bytes.saturating_add(pool.returning.bytes),
            budget: pool.budget,
        }
    }
}

impl<A: PoolAllocator> std::fmt::Debug for OffscreenPool<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OffscreenPool")
            .field("pool", &self.pool)
            .field("leases", &self.leases.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::convert::Infallible;
    use std::rc::Rc;
    use std::time::Duration;

    use koke_gpu::{ImageFormat, ImageUsage, MemoryCategory};
    use koke_resource::pool::{Holding, PoolAllocator, PoolError, PoolKey, TrimReason};
    use koke_resource::retire::GpuPoint;
    use koke_time::MonoTime;

    use super::{
        OffscreenDesc, OffscreenKind, OffscreenPool, OffscreenStats, OffscreenUse, SharedItem,
    };

    /// A fake pool item: its census holding and last use, shared with its clones.
    #[derive(Clone, Debug)]
    struct Fake(Rc<FakeInner>);

    #[derive(Debug)]
    struct FakeInner {
        holding: Cell<Option<Holding<OffscreenKind>>>,
        last_use: Cell<GpuPoint>,
    }

    impl Fake {
        fn holding(&self) -> Option<Holding<OffscreenKind>> {
            self.0.holding.get()
        }

        fn used_until(&self, point: u64) {
            self.0.last_use.set(GpuPoint::new(point));
        }

        /// A watcher that does not count as a holder.
        fn watch(&self) -> std::rc::Weak<FakeInner> {
            Rc::downgrade(&self.0)
        }
    }

    impl SharedItem for Fake {
        fn same(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }

        fn is_unshared(&self) -> bool {
            Rc::strong_count(&self.0) == 1
        }

        fn last_use(&self) -> GpuPoint {
            self.0.last_use.get()
        }
    }

    /// Fake items of 8 bytes a pixel.
    struct Fakes;

    impl PoolAllocator for Fakes {
        type Desc = ();
        type Item = Fake;
        type Purpose = OffscreenKind;
        type Error = Infallible;

        fn bytes(&self, key: &PoolKey<()>) -> Result<u64, Infallible> {
            Ok(u64::from(key.width()) * u64::from(key.height()) * 8)
        }

        fn allocate(&mut self, _: &PoolKey<()>) -> Result<Fake, Infallible> {
            Ok(Fake(Rc::new(FakeInner {
                holding: Cell::new(None),
                last_use: Cell::new(GpuPoint::ZERO),
            })))
        }

        fn count_as(item: &mut Fake, holding: Holding<OffscreenKind>) {
            item.0.holding.set(Some(holding));
        }
    }

    const BIG: u64 = 1 << 30;

    fn at(secs: f64) -> MonoTime {
        MonoTime::ORIGIN
            .checked_add(Duration::from_secs_f64(secs))
            .expect("a time")
    }

    fn stats(returning: usize, idle: usize) -> OffscreenStats {
        OffscreenStats { returning, idle }
    }

    fn layer(pool: &mut OffscreenPool<Fakes>, w: u32, h: u32) -> Fake {
        pool.lease(w, h, (), OffscreenKind::Layer).expect("a lease")
    }

    /// A given-back item counts as returning at once, becomes idle once its last use
    /// completes, and is let go once idle for two seconds.
    #[test]
    fn a_given_back_item_returns_then_idles_then_goes() {
        let mut pool = OffscreenPool::new(Fakes, BIG);
        let item = layer(&mut pool, 100, 60);
        assert_eq!(item.holding(), Some(Holding::Leased(OffscreenKind::Layer)));
        let watch = item.watch();
        item.used_until(5);
        assert!(pool.give_back(item));
        let held = || Fake(watch.upgrade().expect("the pool holds it"));
        assert_eq!(held().holding(), Some(Holding::Returning));
        assert_eq!(pool.stats(), stats(1, 0));

        pool.maintain(at(1.0), GpuPoint::new(4));
        assert_eq!(pool.stats(), stats(1, 0), "its last use still runs");
        assert_eq!(held().holding(), Some(Holding::Returning));

        pool.maintain(at(1.5), GpuPoint::new(5));
        assert_eq!(pool.stats(), stats(0, 1));
        assert_eq!(held().holding(), Some(Holding::Idle));

        pool.maintain(at(3.499), GpuPoint::new(9));
        assert_eq!(pool.stats(), stats(0, 1), "not idle for two seconds yet");
        pool.maintain(at(3.5), GpuPoint::new(9));
        assert_eq!(pool.stats(), stats(0, 0));
        assert!(watch.upgrade().is_none(), "let go");
    }

    /// Judgment-log 149.7 (the window shot's room in the pool, plan D10 [R15]): what a lease
    /// must fit beside counts a leased item, and a given-back one until it is idle: while
    /// something holds it, and once nothing does while its last use still runs (returning:
    /// the maintenance took its lease back, so the pool no longer counts it as leased); an
    /// idle item is not counted (a lease lets it go to make room).
    #[test]
    fn the_offscreen_use_counts_leased_and_returning_bytes() {
        let budget = 1 << 20;
        let mut pool = OffscreenPool::new(Fakes, budget);
        assert_eq!(pool.usage(), OffscreenUse { in_use: 0, budget });
        let class = 128 * 64 * 8;
        let item = layer(&mut pool, 100, 60);
        let watch = item.watch();
        assert_eq!(pool.usage().in_use, class, "leased, at its size class");

        item.used_until(5);
        assert!(pool.give_back(item));
        assert_eq!(pool.usage().in_use, class, "given back");
        pool.maintain(at(1.0), GpuPoint::new(4));
        assert!(watch.upgrade().is_some(), "the pool still holds it");
        assert_eq!(pool.stats(), stats(1, 0));
        assert_eq!(
            pool.usage().in_use,
            class,
            "returning: its last use still runs"
        );

        pool.maintain(at(1.5), GpuPoint::new(5));
        assert_eq!(pool.stats(), stats(0, 1));
        assert_eq!(pool.usage(), OffscreenUse { in_use: 0, budget }, "idle");

        pool.set_budget(budget / 2);
        assert_eq!(pool.usage().budget, budget / 2);
    }

    /// W7C-R3-2 of the m8 review: the returns a maintenance takes in are counted as they
    /// come back, whatever new returns it queues: one completed while another came in the
    /// same maintenance counts 1 (the returning count stayed at 1), once; a return let go
    /// after a trim is room back too.
    #[test]
    fn a_return_taken_in_is_counted_though_a_new_one_comes_with_it() {
        let mut pool = OffscreenPool::new(Fakes, BIG);
        let first = layer(&mut pool, 64, 64);
        let second = layer(&mut pool, 64, 64);
        first.used_until(5);
        second.used_until(9);
        assert!(pool.give_back(first));
        pool.maintain(at(0.0), GpuPoint::new(4));
        assert_eq!(pool.take_returned(), 0, "its last use still runs");
        assert_eq!(pool.stats(), stats(1, 0));

        drop(second);
        pool.maintain(at(0.5), GpuPoint::new(5));
        assert_eq!(pool.stats(), stats(1, 1), "one taken in, one new return");
        assert_eq!(pool.take_returned(), 1, "the one taken in");
        assert_eq!(pool.take_returned(), 0, "told once");

        pool.trim(TrimReason::MemoryPressure);
        pool.maintain(at(1.0), GpuPoint::new(9));
        assert_eq!(pool.stats(), stats(0, 0));
        assert_eq!(pool.take_returned(), 1, "let go after the trim");
    }

    /// An item that something else still holds (a pending draw, a frame) stays out of the
    /// pool, though its lessee gave it back and its last use so far completed: a new lease
    /// of its size class gets another item. Once nothing holds it, its return waits for the
    /// last use it then has.
    #[test]
    fn a_held_item_stays_out_of_the_pool() {
        let mut pool = OffscreenPool::new(Fakes, BIG);
        let item = layer(&mut pool, 64, 64);
        let pending_draw = item.clone();
        assert!(pool.give_back(item));
        pool.maintain(at(1.0), GpuPoint::new(100));
        assert_eq!(pool.stats(), stats(1, 0));
        let other = layer(&mut pool, 64, 64);
        assert!(!other.same(&pending_draw), "not reused while held");

        pending_draw.used_until(101);
        drop(pending_draw);
        pool.maintain(at(2.0), GpuPoint::new(100));
        assert_eq!(
            pool.stats(),
            stats(1, 0),
            "the draw's submission still runs"
        );
        pool.maintain(at(2.5), GpuPoint::new(101));
        assert_eq!(pool.stats(), stats(0, 1));
        drop(other);
    }

    /// An item its lessee drops without giving it back goes back to the pool at the next
    /// maintenance, and the next lease of its key reuses it.
    #[test]
    fn a_dropped_item_goes_back_to_the_pool() {
        let mut pool = OffscreenPool::new(Fakes, BIG);
        let item = layer(&mut pool, 64, 64);
        let watch = item.watch();
        drop(item);
        assert_eq!(
            pool.stats(),
            stats(0, 0),
            "still leased until the maintenance"
        );
        pool.maintain(at(1.0), GpuPoint::ZERO);
        assert_eq!(pool.stats(), stats(0, 1));
        let again = pool
            .lease(1, 1, (), OffscreenKind::Snapshot)
            .expect("a lease");
        assert!(Rc::ptr_eq(&again.0, &watch.upgrade().expect("kept")));
        assert_eq!(
            again.holding(),
            Some(Holding::Leased(OffscreenKind::Snapshot))
        );
        assert_eq!(pool.stats(), stats(0, 0));
    }

    /// An item given back twice, or one of another pool, changes nothing.
    #[test]
    fn only_a_lease_of_this_pool_is_given_back_once() {
        let mut pool = OffscreenPool::new(Fakes, BIG);
        let mut other = OffscreenPool::new(Fakes, BIG);
        let item = layer(&mut pool, 64, 64);
        let foreign = layer(&mut other, 64, 64);
        assert!(!pool.give_back(foreign));
        assert!(pool.give_back(item.clone()));
        assert!(pool.give_back(item));
        assert_eq!(pool.stats(), stats(1, 0));
        pool.maintain(at(0.0), GpuPoint::ZERO);
        assert_eq!(pool.stats(), stats(0, 1));
    }

    /// The budget counts leased, returning and idle items: a lease past it is refused and
    /// changes nothing; idle items are let go to make room.
    #[test]
    fn a_lease_past_the_budget_is_refused() {
        let one = 64 * 64 * 8;
        let mut pool = OffscreenPool::new(Fakes, 2 * one);
        let first = layer(&mut pool, 64, 64);
        let second = layer(&mut pool, 64, 64);
        assert!(matches!(
            pool.lease(64, 64, (), OffscreenKind::Layer),
            Err(PoolError::OverBudget { needed, budget, in_use })
                if needed == one && budget == 2 * one && in_use == 2 * one
        ));
        assert!(pool.give_back(first));
        drop(second);
        pool.maintain(at(0.0), GpuPoint::ZERO);
        assert_eq!(pool.stats(), stats(0, 2));
        let wide = layer(&mut pool, 65, 64);
        assert_eq!(pool.stats(), stats(0, 0), "both idle items went for room");
        drop(wide);
        pool.maintain(at(0.5), GpuPoint::ZERO);
        assert_eq!(pool.stats(), stats(0, 1));
        pool.set_budget(0);
        assert_eq!(pool.stats(), stats(0, 0));
    }

    /// `trim` lets go of the idle items at once; a returning one is let go, not kept idle,
    /// once its last use completes.
    #[test]
    fn trim_lets_go_of_idle_and_returning_items() {
        let mut pool = OffscreenPool::new(Fakes, BIG);
        let idle = layer(&mut pool, 64, 64);
        let returning = layer(&mut pool, 64, 64);
        let (idle_watch, returning_watch) = (idle.watch(), returning.watch());
        returning.used_until(7);
        pool.give_back(idle);
        pool.give_back(returning);
        pool.maintain(at(0.0), GpuPoint::new(1));
        assert_eq!(pool.stats(), stats(1, 1));
        pool.trim(TrimReason::VtLeave);
        assert_eq!(pool.stats(), stats(1, 0));
        assert!(idle_watch.upgrade().is_none());
        pool.maintain(at(0.1), GpuPoint::new(7));
        assert_eq!(pool.stats(), stats(0, 0));
        assert!(returning_watch.upgrade().is_none());
    }

    #[test]
    fn each_holding_has_its_census_category() {
        for (holding, category) in [
            (Holding::Leased(OffscreenKind::Layer), MemoryCategory::Layer),
            (
                Holding::Leased(OffscreenKind::Snapshot),
                MemoryCategory::Snapshot,
            ),
            (
                Holding::Leased(OffscreenKind::Thumbnail),
                MemoryCategory::Layer,
            ),
            (Holding::Returning, MemoryCategory::PoolReturning),
            (Holding::Idle, MemoryCategory::PoolIdle),
        ] {
            assert_eq!(super::category(holding), category, "{holding:?}");
        }
    }

    /// The renderer's images are FP16 of their size class, with one level.
    #[test]
    fn offscreen_images_are_fp16_of_their_size_class() {
        let image = OffscreenDesc::FP16.image(1280, 64);
        assert_eq!((image.width, image.height), (1280, 64));
        assert_eq!(image.format, ImageFormat::Rgba16Float);
        assert_eq!(
            image.usage,
            ImageUsage {
                sampled: true,
                render_target: true,
                upload_dst: false,
                copy_src: true,
            }
        );
        assert_eq!(image.mip_levels, 1);
        assert!(!image.opaque);
        assert_eq!(image.category, MemoryCategory::PoolIdle);
    }

    /// A thumbnail's image has the mip chain of its size class (4 levels at most), which the
    /// blits that fill it read from and write to (m4-plan E9, E13; ADR-014's M4 addendum,
    /// 7).
    #[test]
    fn thumbnail_images_have_the_mip_chain_of_their_size_class() {
        let image = OffscreenDesc::FP16_MIPMAPPED.image(1280, 64);
        assert_eq!((image.width, image.height), (1280, 64));
        assert_eq!(image.format, ImageFormat::Rgba16Float);
        assert_eq!(
            image.usage,
            ImageUsage {
                sampled: true,
                render_target: true,
                upload_dst: true,
                copy_src: true,
            }
        );
        assert_eq!(image.mip_levels, 4, "down to an eighth");
        assert_eq!(OffscreenDesc::FP16_MIPMAPPED.image(4, 2).mip_levels, 3);
        assert_eq!(OffscreenDesc::FP16_MIPMAPPED.image(1, 1).mip_levels, 1);
        assert_ne!(
            OffscreenDesc::FP16_MIPMAPPED,
            OffscreenDesc::FP16,
            "pooled apart"
        );
        assert_eq!(
            OffscreenDesc::of(OffscreenKind::Thumbnail),
            OffscreenDesc::FP16_MIPMAPPED
        );
        assert_eq!(OffscreenDesc::of(OffscreenKind::Layer), OffscreenDesc::FP16);
        assert_eq!(
            OffscreenDesc::of(OffscreenKind::Snapshot),
            OffscreenDesc::FP16
        );
    }
}
