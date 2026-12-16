// SPDX-License-Identifier: GPL-3.0-or-later
//! The backdrops of one output: logical handles to what frames captured, resolved when a
//! frame is finished (ADR-003 decision 2); the output's chain of halved images that its
//! blurs share ([`crate::blur`]), and the content cache of its glasses ([`glasses`]).

mod glasses;

use std::collections::BTreeMap;
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use koke_geom::{Framebuffer, Rect, Size};
use koke_gpu::{GpuError, Image, MemoryCategory};

pub(crate) use glasses::GlassCache;
pub use glasses::GlassStats;

use crate::blur::{BlurLayout, level_size};
use crate::ops::{BackdropEffect, BlurFilter, Glass, GlassId};
use crate::renderer::RenderError;

/// A logical handle to a captured backdrop: a key of the [`Backdrops`] of the output whose
/// frame captured it ([`FrameRecorder::capture`](crate::FrameRecorder::capture)).
///
/// Cheap to clone; the clones are the same key. Once every clone is dropped, the next
/// finished frame of its output retires the backdrop.
#[derive(Clone)]
pub struct BackdropKey(Rc<KeyId>);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct KeyId {
    table: u64,
    serial: u64,
}

impl BackdropKey {
    /// True if no clone of it exists but this one.
    pub(crate) fn is_unshared(&self) -> bool {
        Rc::strong_count(&self.0) == 1
    }
}

impl PartialEq for BackdropKey {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for BackdropKey {}

impl fmt::Debug for BackdropKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BackdropKey({}/{})", self.0.table, self.0.serial)
    }
}

/// The backdrops captured on one output, by key. Kept with the output's scene and lent to
/// each of its frames with it ([`Renderer::frame`](crate::Renderer::frame)).
///
/// The frame that captures a backdrop draws it after the capture; later frames draw it once
/// that frame was submitted. The key of a frame that was dropped or failed draws nothing,
/// and so does a key of another output's backdrops.
///
/// Each backdrop that a finished frame captured inside the scene has a GPU image of its
/// area's size, or for a blur its last level's ([`crate::blur`]) (census category
/// EffectCache). A finished frame frees the images of the backdrops that can no longer draw,
/// after giving them to its own captures of the same size. The images of the chain of
/// halved images that the blurs share are kept for the scene's size (EffectCache too).
///
/// It also keeps the blurs of the output's glasses for reuse ([`FrameRecorder::glass`]) and
/// for drawing in place of a capture ([`FrameRecorder::glass_kept`]): they go with the table
/// (a device rebuild makes new backdrops, whose glasses blur anew), with
/// [`Backdrops::forget_glass`], or once [`GlassCache::MAX`] others were drawn since. It
/// lists the glasses whose kept blur was drawn after something under them changed, or that
/// had none to draw, until they are blurred anew ([`Backdrops::stale_glasses`]), or, keeping
/// no blur, made no more ([`Backdrops::retain_stale`]).
///
/// The blur images (the chain's levels and the blurs' own images, the kept ones among them)
/// hold at most [`BLUR_BYTES`] (m6-plan 4.11): before allocating one, a finished frame
/// forgets the least recently drawn kept blurs that nothing else holds until it fits, and
/// past that the frame fails with [`RenderError::BlurImages`]. A forgotten image counts no
/// more from then on, though the GPU device frees it only once the submissions that used it
/// are done: for that while the device may hold a frame's worth more.
///
/// [`FrameRecorder::glass`]: crate::FrameRecorder::glass
/// [`FrameRecorder::glass_kept`]: crate::FrameRecorder::glass_kept
#[derive(Debug)]
pub struct Backdrops<I = Image> {
    table: u64,
    next_serial: u64,
    /// The frame whose captures are pending.
    frame: u64,
    entries: BTreeMap<u64, Entry<I>>,
    /// The chain of halved images (level 1 first) and the scene size they are for.
    chain: Vec<I>,
    chain_scene: Option<Size<i32, Framebuffer>>,
    glasses: GlassCache,
    /// The most bytes the blur images hold at once ([`BLUR_BYTES`]).
    blur_budget: u64,
}

/// The most bytes that the blur images of one output's backdrops hold at once (m6-plan 4.11:
/// the chain's levels and the blurs' own images, those the content cache keeps among them).
pub const BLUR_BYTES: u64 = 64 << 20;

/// The bytes of a texel of a backdrop's image: FP16 RGBA ([`Renderer::create_backdrop`]).
///
/// [`Renderer::create_backdrop`]: crate::Renderer
const TEXEL_BYTES: u64 = 8;

/// The bytes of a backdrop's image of `size` texels.
fn image_bytes((w, h): (u32, u32)) -> u64 {
    u64::from(w) * u64::from(h) * TEXEL_BYTES
}

/// An image a [`Backdrops`] keeps, by its size in texels (a GPU [`Image`]; the tests' fakes).
/// Public only as the bound of the table's methods: the crate does not export it.
pub trait BackdropImage {
    /// Its size in texels (width, height).
    fn texels(&self) -> (u32, u32);
}

impl BackdropImage for Image {
    fn texels(&self) -> (u32, u32) {
        self.size()
    }
}

/// The error of a failed allocation of a frame's blur images: running out of memory is
/// [`RenderError::BlurImages`] (the caller can drop the output's blur to its tint), anything
/// else (a device loss among them) as it is.
pub(crate) fn blur_images_error(e: GpuError) -> RenderError {
    match e {
        GpuError::OutOfMemory { .. } => RenderError::BlurImages(e),
        e => RenderError::Gpu(e),
    }
}

/// The error of blur images past the output's [`BLUR_BYTES`]: as running out of the effect
/// cache's memory.
fn over_budget() -> RenderError {
    RenderError::BlurImages(GpuError::OutOfMemory {
        category: MemoryCategory::EffectCache,
    })
}

#[derive(Debug)]
struct Entry<I> {
    handle: Weak<KeyId>,
    /// The captured part of the scene; `None` if the capture lay outside it.
    area: Option<Rect<i32, Framebuffer>>,
    /// What the capture does to it, and for a blur where its levels lie.
    effect: BackdropEffect,
    blur: Option<BlurLayout>,
    state: State,
    /// The processed pixels of `area` (a blur's last level), from the finish of the
    /// capturing frame on.
    image: Option<I>,
}

/// What a backdrop draws in the current frame ([`Backdrops::drawable`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawable {
    /// The part of the scene it draws.
    pub(crate) area: Rect<i32, Framebuffer>,
    /// A blur's filter and layout.
    pub(crate) blur: Option<(BlurFilter, BlurLayout)>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum State {
    /// Captured by this frame, which is not submitted yet.
    Pending { frame: u64 },
    /// Captured by a submitted frame.
    Submitted,
}

impl Default for Backdrops {
    fn default() -> Self {
        Self::new()
    }
}

impl Backdrops {
    /// An empty table.
    pub fn new() -> Self {
        Self::empty()
    }
}

impl<I> Backdrops<I> {
    /// An empty table of images of `I`.
    pub(crate) fn empty() -> Self {
        static NEXT_TABLE: AtomicU64 = AtomicU64::new(0);
        Self {
            table: NEXT_TABLE.fetch_add(1, Ordering::Relaxed),
            next_serial: 0,
            frame: 0,
            entries: BTreeMap::new(),
            chain: Vec::new(),
            chain_scene: None,
            glasses: GlassCache::default(),
            blur_budget: BLUR_BYTES,
        }
    }

    /// Keeps the blur images within `bytes` instead of [`BLUR_BYTES`] (the tests' small
    /// outputs reach it so).
    #[cfg(any(test, feature = "testing"))]
    pub fn set_blur_budget(&mut self, bytes: u64) {
        self.blur_budget = bytes;
    }

    /// Identifies this table among those the process made: another table (an output's
    /// scene replaced, its device rebuilt) has another generation, and draws none of this
    /// one's keys.
    pub fn generation(&self) -> u64 {
        self.table
    }

    /// How often the output's glasses were blurred and reused.
    pub fn glass_stats(&self) -> GlassStats {
        self.glasses.stats()
    }

    /// Forgets `glass`'s blur (its window went): its backdrop goes once no key holds it, and
    /// the glass is no longer stale.
    pub fn forget_glass(&mut self, glass: GlassId) {
        self.glasses.forget(glass);
    }

    /// The output's stale glasses, by id, with how often each was marked since it was last
    /// blurred anew: a glass whose kept blur was drawn after something under it changed, and
    /// one that had no kept blur to draw
    /// ([`FrameRecorder::glass_kept`](crate::FrameRecorder::glass_kept)). A glass leaves the
    /// list when a frame blurs it anew ([`FrameRecorder::glass`](crate::FrameRecorder::glass)),
    /// when it is forgotten ([`Backdrops::forget_glass`]), and, once no blur of it is kept
    /// (none was, or the cache let it go), when the caller's latest frame did not make it
    /// ([`Backdrops::retain_stale`]).
    pub fn stale_glasses(&self) -> Vec<(GlassId, u64)> {
        self.glasses.stale().collect()
    }

    /// The output's latest frame made the glasses `made` names (judgment-log 145): the stale
    /// marks of the others that keep no blur here go. Such a mark guards no blur (a kept one
    /// stays marked, so that it is not reused before it is blurred anew), and a glass made
    /// again with none to draw is marked again; so the list stays within the glasses the
    /// caller's frames make and the blurs kept ([`GlassCache::MAX`]), however many ids the
    /// caller's glasses had before.
    pub fn retain_stale(&mut self, made: impl Fn(GlassId) -> bool) {
        self.glasses.retain_stale(made);
    }

    /// The backdrop of `key` (a glass's blur) is drawn in the current frame: its glass is
    /// drawn as recently used, and counted once a frame: as kept if this frame served it
    /// through [`Backdrops::glass_kept`], else as a reuse (a frame that captured or reused it
    /// through [`FrameRecorder::glass`](crate::FrameRecorder::glass) counted it already).
    pub(crate) fn glass_drawn(&mut self, key: &BackdropKey) {
        let frame = self.frame;
        self.glasses.drawn(key, frame);
    }
}

impl<I: BackdropImage> Backdrops<I> {
    /// Starts a frame: the captures of earlier frames that were not submitted no longer draw.
    pub(crate) fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// The kept blur of `glass` on a scene of `scene` size, served for drawing in the current
    /// frame in place of a capture, whatever changed under the glass ([`GlassCache::kept`]);
    /// `None` if there is none. The glass is marked stale when `changed_below` (what lies
    /// under it changed since the frame that last drew it) or when it has no kept blur; a
    /// glass that lies outside the scene has none and is not marked.
    pub(crate) fn glass_kept(
        &mut self,
        glass: &Glass,
        scene: Size<i32, Framebuffer>,
        changed_below: bool,
    ) -> Option<BackdropKey> {
        let read = glass.filter.read_region(glass.region, scene)?;
        let key = self
            .glasses
            .kept(glass, read, |key| self.drawable_area(key).is_some());
        if changed_below || key.is_none() {
            self.glasses.mark_stale(glass.id);
        }
        if key.is_some() {
            let frame = self.frame;
            self.glasses.kept_served(glass.id, frame);
        }
        key
    }

    /// A new key for a capture of the current frame, of `area` of the scene, by `effect`
    /// (a blur's levels lie as `blur` says).
    pub(crate) fn reserve(
        &mut self,
        area: Option<Rect<i32, Framebuffer>>,
        effect: BackdropEffect,
        blur: Option<BlurLayout>,
    ) -> BackdropKey {
        let serial = self.next_serial;
        self.next_serial += 1;
        let key = BackdropKey(Rc::new(KeyId {
            table: self.table,
            serial,
        }));
        self.entries.insert(
            serial,
            Entry {
                handle: Rc::downgrade(&key.0),
                area,
                effect,
                blur,
                state: State::Pending { frame: self.frame },
                image: None,
            },
        );
        key
    }

    /// Whether `key` is one of this table's.
    pub(crate) fn holds(&self, key: &BackdropKey) -> bool {
        key.0.table == self.table
    }

    /// The part of the scene that `key` draws in the current frame, or `None` if it draws
    /// nothing.
    pub(crate) fn drawable_area(&self, key: &BackdropKey) -> Option<Rect<i32, Framebuffer>> {
        if !self.holds(key) {
            return None;
        }
        let entry = self.entries.get(&key.0.serial)?;
        match entry.state {
            State::Submitted => entry.area,
            State::Pending { frame } if frame == self.frame => entry.area,
            State::Pending { .. } => None,
        }
    }

    /// What `key` draws in the current frame, or `None` if it draws nothing.
    pub(crate) fn drawable(&self, key: &BackdropKey) -> Option<Drawable> {
        let area = self.drawable_area(key)?;
        let entry = self.entries.get(&key.0.serial)?;
        let blur = match (entry.effect, &entry.blur) {
            (BackdropEffect::Blur(filter), Some(layout)) => Some((filter, layout.clone())),
            _ => None,
        };
        Some(Drawable { area, blur })
    }

    /// The current frame's number (it counts the frames begun).
    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    /// The content cache of the output's glasses.
    pub(crate) fn glasses(&self) -> &GlassCache {
        &self.glasses
    }

    /// The content cache of the output's glasses.
    pub(crate) fn glasses_mut(&mut self) -> &mut GlassCache {
        &mut self.glasses
    }

    /// Records that the current frame was submitted: its captures draw in later frames.
    pub(crate) fn commit_frame(&mut self) {
        let frame = self.frame;
        for entry in self.entries.values_mut() {
            if entry.state == (State::Pending { frame }) {
                entry.state = State::Submitted;
            }
        }
    }

    /// The image of the backdrop of `key` if it draws in the current frame.
    pub(crate) fn image(&self, key: &BackdropKey) -> Option<&I> {
        self.drawable_area(key)?;
        self.entries.get(&key.0.serial)?.image.as_ref()
    }

    /// Retires the backdrops that can no longer draw ([`Backdrops::retire`]), then gives the
    /// capture of each of `keys` (captures of the current frame) an image of its area's
    /// size (a blur's: its last level's): the image of a retired backdrop of that size, or a
    /// new one from `create`. Drops the retired images left over; the GPU device frees them
    /// once its submissions no longer use them.
    ///
    /// A blur's image is kept within the blur budget ([`BLUR_BYTES`]; `make_room`): past it,
    /// [`RenderError::BlurImages`], as when `create` runs out of memory for one. Another
    /// error of `create` is [`RenderError::Gpu`].
    ///
    /// Keys of another table or frame, captures outside the scene and captures that have an
    /// image are left as they are. On an error, the captures before it keep their images.
    pub(crate) fn prepare_images<'k>(
        &mut self,
        keys: impl IntoIterator<Item = &'k BackdropKey>,
        mut create: impl FnMut(Size<i32, Framebuffer>) -> Result<I, GpuError>,
    ) -> Result<(), RenderError> {
        let mut spare = self.retire();
        let frame = self.frame;
        for key in keys {
            if key.0.table != self.table {
                continue;
            }
            let Some(entry) = self.entries.get(&key.0.serial) else {
                continue;
            };
            let Some(area) = entry.area else {
                continue;
            };
            if entry.state != (State::Pending { frame }) || entry.image.is_some() {
                continue;
            }
            let size = entry
                .blur
                .as_ref()
                .map_or(area.size(), BlurLayout::image_size);
            let wanted = (size.w().unsigned_abs(), size.h().unsigned_abs());
            let blur = entry.blur.is_some();
            if blur {
                self.make_room(image_bytes(wanted), &mut spare)?;
            }
            let image = match spare.iter().position(|i| i.texels() == wanted) {
                Some(at) => spare.swap_remove(at),
                None if blur => create(size).map_err(blur_images_error)?,
                None => create(size)?,
            };
            if let Some(entry) = self.entries.get_mut(&key.0.serial) {
                entry.image = Some(image);
            }
        }
        Ok(())
    }

    /// Gives the chain the images of levels 1 to `levels` of a scene of `scene` size (a
    /// level's image of [`level_size`]), from `create`; the images of another scene size
    /// are dropped first. The levels it lacks are allocated only if they fit in the blur
    /// budget with the rest (`make_room`). Past it, or when `create` runs out of memory,
    /// [`RenderError::BlurImages`]; on an error, the levels before it keep their images.
    pub(crate) fn prepare_chain(
        &mut self,
        scene: Size<i32, Framebuffer>,
        levels: u32,
        mut create: impl FnMut(Size<i32, Framebuffer>) -> Result<I, GpuError>,
    ) -> Result<(), RenderError> {
        if self.chain_scene != Some(scene) {
            self.chain.clear();
            self.chain_scene = Some(scene);
        }
        let lacking: u64 = (self.chain.len() as u32 + 1..=levels)
            .map(|level| {
                let size = level_size(scene, level);
                image_bytes((size.w().unsigned_abs(), size.h().unsigned_abs()))
            })
            .sum();
        self.make_room(lacking, &mut Vec::new())?;
        while self.chain.len() < levels as usize {
            let level = self.chain.len() as u32 + 1;
            let image = create(level_size(scene, level)).map_err(blur_images_error)?;
            self.chain.push(image);
        }
        Ok(())
    }

    /// Makes room for `bytes` more of blur images within the budget: forgets the least
    /// recently drawn glasses whose backdrops nothing but the content cache holds (none of
    /// the current frame's: its display list holds those), and retires their backdrops into
    /// `spare`, until they fit. Past the budget still, [`RenderError::BlurImages`].
    fn make_room(&mut self, bytes: u64, spare: &mut Vec<I>) -> Result<(), RenderError> {
        while self.blur_bytes().saturating_add(bytes) > self.blur_budget {
            if !self.glasses.forget_unheld() {
                return Err(over_budget());
            }
            spare.extend(self.retire());
        }
        Ok(())
    }

    /// The bytes the blur images hold: the chain's levels and the images of the blurs'
    /// backdrops (the content cache's among them). Retired images are no longer counted,
    /// though the GPU device frees them only once its submissions no longer use them.
    pub(crate) fn blur_bytes(&self) -> u64 {
        let chain: u64 = self.chain.iter().map(|i| image_bytes(i.texels())).sum();
        let blurs: u64 = self
            .entries
            .values()
            .filter(|e| e.blur.is_some())
            .filter_map(|e| e.image.as_ref())
            .map(|i| image_bytes(i.texels()))
            .sum();
        chain + blurs
    }

    /// The chain's image of level `level` (1 or more), if it has one.
    pub(crate) fn chain_level(&self, level: u32) -> Option<&I> {
        self.chain.get(level.checked_sub(1)? as usize)
    }

    /// Forgets the backdrops that can no longer draw: those whose keys were all dropped, and
    /// the captures of earlier frames that were not submitted. Returns their images.
    fn retire(&mut self) -> Vec<I> {
        let frame = self.frame;
        let mut images = Vec::new();
        self.entries.retain(|_, e| {
            let keep = e.handle.strong_count() > 0
                && match e.state {
                    State::Submitted => true,
                    State::Pending { frame: f } => f == frame,
                };
            if !keep {
                images.extend(e.image.take());
            }
            keep
        });
        images
    }

    /// The number of backdrops the table holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Glass;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn size(w: i32, h: i32) -> Size<i32, Framebuffer> {
        Size::new(w, h).unwrap()
    }

    /// An image of the tests: its size alone.
    #[derive(Debug)]
    struct Fake((u32, u32));

    impl BackdropImage for Fake {
        fn texels(&self) -> (u32, u32) {
            self.0
        }
    }

    fn fake(size: Size<i32, Framebuffer>) -> Result<Fake, GpuError> {
        Ok(Fake((size.w().unsigned_abs(), size.h().unsigned_abs())))
    }

    fn refused(r: Result<(), RenderError>) -> bool {
        matches!(
            r,
            Err(RenderError::BlurImages(GpuError::OutOfMemory {
                category: MemoryCategory::EffectCache
            }))
        )
    }

    /// CP-M6-R R3-1: a table's generation is its own, kept while it lives; a new table's is
    /// another, whose keys it holds and the other's it does not.
    #[test]
    fn a_new_table_is_of_another_generation() {
        let mut first = Backdrops::<Fake>::empty();
        let second = Backdrops::<Fake>::empty();
        assert_ne!(first.generation(), second.generation());
        let key = first.reserve(None, BackdropEffect::Copy, None);
        assert_eq!(first.generation(), first.generation());
        assert!(first.holds(&key) && !second.holds(&key));
    }

    /// m6-plan 4.11: the chain of an 8K scene's levels 1 and 2 (82,944,000 bytes of FP16) is
    /// past the 64 MiB, so nothing of it is allocated and the frame's blur is refused as if
    /// out of memory; a 4K scene's fits.
    #[test]
    fn the_chain_is_kept_within_the_blur_bytes() {
        let mut b = Backdrops::<Fake>::empty();
        let mut made = 0;
        let r = b.prepare_chain(size(7680, 4320), 2, |s| {
            made += 1;
            fake(s)
        });
        assert!(refused(r));
        assert_eq!(made, 0, "nothing is allocated past the budget");
        assert_eq!(b.blur_bytes(), 0);
        b.prepare_chain(size(3840, 2160), 2, fake).unwrap();
        assert_eq!(b.blur_bytes(), (1920 * 1080 + 960 * 540) * 8);
        assert!(b.chain_level(2).is_some());
    }

    /// A full-screen glass of a 4K scene at its first level.
    fn wide_glass(id: u64) -> Glass {
        Glass {
            id: GlassId(id),
            context: 1,
            region: Rect::from_size(size(3840, 2160)),
            filter: BlurFilter::new(1.0),
        }
    }

    /// The scene of the tests' glasses.
    fn scene() -> Size<i32, Framebuffer> {
        size(3840, 2160)
    }

    /// A glass over `region` of the 4K scene at its first level.
    fn glass_at(id: u64, region: Rect<i32, Framebuffer>) -> Glass {
        Glass {
            id: GlassId(id),
            context: 1,
            region,
            filter: BlurFilter::new(1.0),
        }
    }

    /// Blurs `glass` anew in the current frame into a backdrop of its own; its key.
    fn blur(b: &mut Backdrops<Fake>, glass: &Glass) -> Result<BackdropKey, RenderError> {
        let layout = BlurLayout::new(scene(), glass.region, &glass.filter);
        let read = layout.as_ref().unwrap().read_region();
        let key = b.reserve(
            Some(glass.region),
            BackdropEffect::Blur(glass.filter),
            layout,
        );
        let frame = b.frame();
        b.glasses_mut().computed(glass, read, key.clone(), frame);
        b.prepare_images([&key], fake)?;
        Ok(key)
    }

    /// A submitted frame that blurs `glass` anew into a backdrop of its own; its key.
    fn blur_frame(b: &mut Backdrops<Fake>, glass: &Glass) -> Result<BackdropKey, RenderError> {
        b.begin_frame();
        let key = blur(b, glass)?;
        b.commit_frame();
        Ok(key)
    }

    /// Whether the current frame would reuse `glass`'s blur with `below` changed under it.
    fn reusable_now(b: &Backdrops<Fake>, glass: &Glass, below: &[Rect<i32, Framebuffer>]) -> bool {
        let read = glass.filter.read_region(glass.region, scene()).unwrap();
        let frame = b.frame();
        b.glasses()
            .reusable(glass, read, below, frame, |k| b.drawable_area(k).is_some())
            .is_some()
    }

    /// Whether a new frame with nothing changed would reuse `glass`'s blur.
    fn reusable_next_frame(b: &mut Backdrops<Fake>, glass: &Glass) -> bool {
        b.begin_frame();
        reusable_now(b, glass, &[])
    }

    /// The kept blurs count in the budget: each 16,588,800 bytes, four fit in the 64 MiB, and
    /// blurring more glasses forgets the least recently drawn ones (whose images go) so that
    /// the images never hold more.
    #[test]
    fn kept_glasses_stay_within_the_blur_bytes_and_the_least_recently_drawn_go() {
        let mut b = Backdrops::<Fake>::empty();
        let glasses: Vec<Glass> = (0..8).map(wide_glass).collect();
        for g in &glasses {
            drop(blur_frame(&mut b, g).expect("room is made"));
            assert!(b.blur_bytes() <= BLUR_BYTES, "{}", b.blur_bytes());
        }
        assert_eq!(b.blur_bytes(), 4 * 1920 * 1080 * 8);
        let kept: Vec<bool> = glasses
            .iter()
            .map(|g| reusable_next_frame(&mut b, g))
            .collect();
        assert_eq!(
            kept,
            [false, false, false, false, true, true, true, true],
            "the least recently drawn went"
        );
    }

    /// A blur whose backdrop something else holds (a drawn element's) is not forgotten to make
    /// room: past the budget then, the new capture is refused and the kept ones still draw.
    #[test]
    fn held_blurs_stay_and_a_capture_past_the_budget_is_refused() {
        let mut b = Backdrops::<Fake>::empty();
        let held: Vec<BackdropKey> = (0..4)
            .map(|i| blur_frame(&mut b, &wide_glass(i)).expect("it fits"))
            .collect();
        assert!(refused(blur_frame(&mut b, &wide_glass(4)).map(drop)));
        assert!(b.blur_bytes() <= BLUR_BYTES);
        b.begin_frame();
        for key in &held {
            assert!(b.image(key).is_some());
        }
    }

    /// The budget can be set lower (the tests' small outputs reach it so).
    #[test]
    fn a_lower_budget_holds() {
        let mut b = Backdrops::<Fake>::empty();
        b.set_blur_budget(1000);
        assert!(refused(b.prepare_chain(size(40, 40), 1, fake)));
        b.prepare_chain(size(20, 20), 1, fake).unwrap();
        assert_eq!(b.blur_bytes(), 800);
    }

    #[test]
    fn a_capture_draws_in_its_own_frame() {
        let mut b = Backdrops::new();
        b.begin_frame();
        let key = b.reserve(Some(rect(1, 2, 3, 4)), BackdropEffect::Copy, None);
        assert_eq!(b.drawable_area(&key), Some(rect(1, 2, 3, 4)));
    }

    #[test]
    fn a_submitted_capture_draws_in_later_frames() {
        let mut b = Backdrops::new();
        b.begin_frame();
        let key = b.reserve(Some(rect(0, 0, 8, 8)), BackdropEffect::Copy, None);
        b.commit_frame();
        b.begin_frame();
        b.retire();
        assert_eq!(b.drawable_area(&key), Some(rect(0, 0, 8, 8)));
    }

    #[test]
    fn an_unsubmitted_capture_draws_nothing_later_and_is_retired() {
        let mut b = Backdrops::new();
        b.begin_frame();
        let key = b.reserve(Some(rect(0, 0, 8, 8)), BackdropEffect::Copy, None);
        b.begin_frame();
        assert_eq!(b.drawable_area(&key), None);
        b.commit_frame();
        assert_eq!(
            b.drawable_area(&key),
            None,
            "a later commit does not revive it"
        );
        b.retire();
        assert_eq!(b.len(), 0);
    }

    #[test]
    fn a_capture_outside_the_scene_draws_nothing() {
        let mut b = Backdrops::new();
        b.begin_frame();
        let key = b.reserve(None, BackdropEffect::Copy, None);
        b.commit_frame();
        assert_eq!(b.drawable_area(&key), None);
    }

    #[test]
    fn keys_of_another_table_draw_nothing() {
        let (mut a, mut b) = (Backdrops::new(), Backdrops::new());
        a.begin_frame();
        b.begin_frame();
        let key = a.reserve(Some(rect(0, 0, 8, 8)), BackdropEffect::Copy, None);
        let _same_serial = b.reserve(Some(rect(0, 0, 4, 4)), BackdropEffect::Copy, None);
        assert_eq!(b.drawable_area(&key), None);
        assert_ne!(key, _same_serial);
    }

    #[test]
    fn dropping_every_clone_retires_the_backdrop() {
        let mut b = Backdrops::new();
        b.begin_frame();
        let key = b.reserve(Some(rect(0, 0, 8, 8)), BackdropEffect::Copy, None);
        let kept = b.reserve(Some(rect(0, 0, 4, 4)), BackdropEffect::Copy, None);
        b.commit_frame();
        let clone = key.clone();
        assert_eq!(clone, key);
        drop(key);
        b.retire();
        assert_eq!(b.len(), 2, "a clone still holds it");
        drop(clone);
        b.retire();
        assert_eq!(b.len(), 1);
        assert_eq!(b.drawable_area(&kept), Some(rect(0, 0, 4, 4)));
    }

    #[test]
    fn retire_keeps_the_pending_captures_of_the_current_frame() {
        let mut b = Backdrops::new();
        b.begin_frame();
        let key = b.reserve(Some(rect(0, 0, 8, 8)), BackdropEffect::Copy, None);
        b.retire();
        assert_eq!(b.drawable_area(&key), Some(rect(0, 0, 8, 8)));
    }

    /// CP-M6-3 G4-6 (J-4390): a glass's blur drawn again in a frame that did not capture it
    /// (the damage lay above it) counts as a reuse once that frame, and keeps the glass in
    /// the content cache as recently drawn; a frame that captured or reused it counts once.
    #[test]
    fn a_glass_drawn_without_a_capture_counts_once_and_stays_recent() {
        let mut b = Backdrops::<Fake>::empty();
        let (one, two) = (wide_glass(1), wide_glass(2));
        let first = blur_frame(&mut b, &one).expect("it fits");
        let second = blur_frame(&mut b, &two).expect("it fits");
        b.begin_frame();
        b.glass_drawn(&first);
        b.glass_drawn(&first);
        b.commit_frame();
        assert_eq!(b.glass_stats().reuses, 1, "once a frame");
        assert_eq!(b.glass_stats().runs, 2);
        b.begin_frame();
        let frame = b.frame();
        b.glasses_mut().reused(one.id, frame);
        b.glass_drawn(&first);
        b.commit_frame();
        assert_eq!(b.glass_stats().reuses, 2, "reused and drawn: once");
        drop((first, second));
        assert!(b.glasses_mut().forget_unheld());
        assert!(
            reusable_next_frame(&mut b, &one),
            "the one drawn last stays"
        );
        assert!(
            !reusable_next_frame(&mut b, &two),
            "the least recently drawn went"
        );
    }

    /// judgment-log 134 (J-10043): a glass's kept blur is served whatever changed under it
    /// (another glass blurred anew under it in the same frame, damage there, its own
    /// staleness), where the cache would not reuse it.
    #[test]
    fn a_kept_blur_is_served_whatever_changed_below() {
        let mut b = Backdrops::<Fake>::empty();
        let glass = glass_at(1, rect(300, 300, 1100, 900));
        let under = glass_at(2, rect(100, 100, 900, 700));
        let key = blur_frame(&mut b, &glass).expect("it fits");
        b.begin_frame();
        let _under = blur(&mut b, &under).expect("it fits");
        assert!(
            !reusable_now(&b, &glass, &[]),
            "a glass under it blurred anew"
        );
        assert_eq!(
            b.glass_kept(&glass, scene(), false),
            Some(key.clone()),
            "kept, though a glass under it blurred anew"
        );
        b.commit_frame();
        b.begin_frame();
        let damage = [rect(400, 400, 500, 500)];
        assert!(!reusable_now(&b, &glass, &damage), "damage under it");
        assert!(reusable_now(&b, &glass, &[]), "nothing else stops a reuse");
        assert_eq!(
            b.glass_kept(&glass, scene(), true),
            Some(key.clone()),
            "kept, though what lies under it changed"
        );
        b.commit_frame();
        b.begin_frame();
        assert_eq!(
            b.glass_kept(&glass, scene(), false),
            Some(key),
            "kept, though it is stale"
        );
    }

    /// judgment-log 134 (J-10043): no kept blur is served for another region, filter or
    /// context than the one it was blurred under, from another table (a device rebuild's), or
    /// when its backdrop no longer draws (a frame that was not submitted blurred it).
    #[test]
    fn a_kept_blur_is_refused_for_another_region_filter_context_or_table_or_a_key_that_no_longer_draws()
     {
        let glass = glass_at(1, rect(300, 300, 1100, 900));
        let mut b = Backdrops::<Fake>::empty();
        let key = blur_frame(&mut b, &glass).expect("it fits");
        b.begin_frame();
        assert_eq!(
            b.glass_kept(&glass, scene(), false),
            Some(key),
            "the glass it was blurred for"
        );
        let others = [
            (
                "moved",
                Glass {
                    region: rect(310, 300, 1110, 900),
                    ..glass
                },
            ),
            (
                "another filter",
                Glass {
                    filter: BlurFilter::new(2.0),
                    ..glass
                },
            ),
            (
                "another context",
                Glass {
                    context: 2,
                    ..glass
                },
            ),
        ];
        for (what, other) in others {
            assert_eq!(b.glass_kept(&other, scene(), false), None, "{what}");
        }
        let mut rebuilt = Backdrops::<Fake>::empty();
        rebuilt.begin_frame();
        assert_eq!(
            rebuilt.glass_kept(&glass, scene(), false),
            None,
            "another table"
        );
        let mut dropped = Backdrops::<Fake>::empty();
        dropped.begin_frame();
        drop(blur(&mut dropped, &glass).expect("it fits"));
        dropped.begin_frame();
        assert_eq!(
            dropped.glass_kept(&glass, scene(), false),
            None,
            "blurred by a frame that was not submitted"
        );
    }

    /// judgment-log 134 (J-10043): a glass whose kept blur is drawn after something under it
    /// changed is stale, counted each time, and its blur is not reused, until a frame blurs it
    /// anew; one drawn with nothing changed under it is not.
    #[test]
    fn a_glass_kept_after_a_change_below_is_stale_until_blurred_anew() {
        let mut b = Backdrops::<Fake>::empty();
        let glass = glass_at(1, rect(300, 300, 1100, 900));
        let key = blur_frame(&mut b, &glass).expect("it fits");
        b.begin_frame();
        let unchanged = b.glass_kept(&glass, scene(), false);
        assert!(b.stale_glasses().is_empty(), "nothing changed under it");
        b.commit_frame();
        b.begin_frame();
        let changed = b.glass_kept(&glass, scene(), true);
        assert_eq!(b.stale_glasses(), [(glass.id, 1)], "drawn after a change");
        assert!(!reusable_now(&b, &glass, &[]), "a stale glass's blur");
        b.commit_frame();
        b.begin_frame();
        b.glass_kept(&glass, scene(), true);
        assert_eq!(b.stale_glasses(), [(glass.id, 2)], "counted");
        b.commit_frame();
        assert_eq!(unchanged, Some(key.clone()));
        assert_eq!(changed, Some(key.clone()));
        drop(key);
        drop(blur_frame(&mut b, &glass).expect("it fits"));
        assert!(b.stale_glasses().is_empty(), "blurred anew");
        assert!(reusable_next_frame(&mut b, &glass), "reused again");
    }

    /// judgment-log 134 (J-10043): a glass that has no kept blur (none, or one of another
    /// region) is stale whatever changed under it, so that its caller lets it blur in turn;
    /// forgetting it takes it off the list. A glass outside the scene, which no blur reads,
    /// is not marked.
    #[test]
    fn a_glass_with_no_kept_blur_is_stale_and_forgetting_it_clears_it() {
        let mut b = Backdrops::<Fake>::empty();
        let new = glass_at(1, rect(300, 300, 1100, 900));
        let blurred = glass_at(2, rect(100, 100, 900, 700));
        drop(blur_frame(&mut b, &blurred).expect("it fits"));
        let moved = Glass {
            region: rect(140, 100, 940, 700),
            ..blurred
        };
        b.begin_frame();
        assert_eq!(b.glass_kept(&new, scene(), false), None);
        assert_eq!(b.glass_kept(&moved, scene(), false), None);
        assert_eq!(
            b.stale_glasses(),
            [(new.id, 1), (moved.id, 1)],
            "nothing kept to draw"
        );
        let outside = glass_at(3, rect(5000, 5000, 5100, 5100));
        assert_eq!(b.glass_kept(&outside, scene(), true), None);
        assert_eq!(b.stale_glasses().len(), 2, "a glass outside the scene");
        b.forget_glass(new.id);
        b.forget_glass(moved.id);
        assert!(b.stale_glasses().is_empty(), "forgotten");
    }

    /// Judgment-log 145 (C5-2 of the M8 review): a stale mark lasts while the caller's latest
    /// frame made the glass or a blur of it is kept. Of a glass whose pieces' ids keep changing
    /// (each frame's piece a new id with no kept blur, so marked stale), the marks of the ids
    /// no frame makes any more go once the caller tells what its frame made, and the list
    /// stays at the latest frame's; a stale glass whose blur is kept stays marked though no
    /// frame makes it, so that its blur is not reused until it is blurred anew.
    #[test]
    fn the_stale_marks_last_while_the_glass_is_made_or_its_blur_kept() {
        let mut b = Backdrops::<Fake>::empty();
        let kept = glass_at(1, rect(100, 100, 900, 700));
        drop(blur_frame(&mut b, &kept).expect("it fits"));
        b.begin_frame();
        assert!(
            b.glass_kept(&kept, scene(), true).is_some(),
            "its kept blur"
        );
        b.commit_frame();
        for n in 0..300 {
            let piece = glass_at(1_000 + n, rect(300, 300, 1100, 900));
            b.begin_frame();
            assert_eq!(
                b.glass_kept(&piece, scene(), false),
                None,
                "a new id keeps none"
            );
            b.commit_frame();
            b.retain_stale(|id| id == piece.id);
            assert_eq!(
                b.stale_glasses(),
                [(kept.id, 1), (piece.id, 1)],
                "after frame {n}"
            );
        }
        assert!(
            !reusable_next_frame(&mut b, &kept),
            "still stale: its blur is not reused"
        );
    }

    /// judgment-log 134 (J-10043): a kept blur drawn counts as kept once a frame and not as a
    /// reuse; one served but not drawn counts nothing, and one drawn in a later frame without
    /// being served there is a reuse.
    #[test]
    fn a_kept_blur_counts_as_kept_once_a_frame_and_not_as_a_reuse() {
        let mut b = Backdrops::<Fake>::empty();
        let glass = glass_at(1, rect(300, 300, 1100, 900));
        let key = blur_frame(&mut b, &glass).expect("it fits");
        b.begin_frame();
        let served = b.glass_kept(&glass, scene(), true);
        b.glass_drawn(&key);
        b.glass_drawn(&key);
        b.commit_frame();
        let counts = |kept, reuses| GlassStats {
            runs: 1,
            reuses,
            batches: 0,
            kept,
        };
        assert_eq!(b.glass_stats(), counts(1, 0), "kept once, no reuse");
        b.begin_frame();
        b.glass_kept(&glass, scene(), false);
        b.commit_frame();
        assert_eq!(b.glass_stats(), counts(1, 0), "served, not drawn");
        b.begin_frame();
        b.glass_drawn(&key);
        b.commit_frame();
        assert_eq!(b.glass_stats(), counts(1, 1), "drawn without being served");
        assert_eq!(served, Some(key));
    }

    /// judgment-log 134 (J-10043, design risk 2): the output's backdrops do not hold a kept
    /// blur they served past what its caller holds: once its frame dropped it, a blur that
    /// needs room under the blur bytes forgets it, where the blurs others hold stay.
    #[test]
    fn a_kept_blur_is_not_held_after_its_frame() {
        let mut b = Backdrops::<Fake>::empty();
        let glasses: Vec<Glass> = (0..5).map(wide_glass).collect();
        drop(blur_frame(&mut b, &glasses[0]).expect("it fits"));
        let held: Vec<BackdropKey> = glasses[1..4]
            .iter()
            .map(|g| blur_frame(&mut b, g).expect("it fits"))
            .collect();
        b.begin_frame();
        let served = b.glass_kept(&glasses[0], scene(), true).expect("served");
        b.glass_drawn(&served);
        drop(served);
        b.commit_frame();
        let fifth = blur_frame(&mut b, &glasses[4]);
        assert!(fifth.is_ok(), "room is made: {fifth:?}");
        assert!(b.blur_bytes() <= BLUR_BYTES);
        b.begin_frame();
        assert_eq!(
            b.glass_kept(&glasses[0], scene(), false),
            None,
            "the kept blur went"
        );
        for key in &held {
            assert!(b.image(key).is_some(), "the held blurs stay");
        }
    }

    /// judgment-log 134 (J-10044): the content cache keeps 256 glasses (every glass of the
    /// output's windows keeps its blur, the ones past the blur area for drawing it); the
    /// 257th forgets the least recently drawn.
    #[test]
    fn the_cache_keeps_256_glasses() {
        let mut b = Backdrops::<Fake>::empty();
        let glasses: Vec<Glass> = (0..=256)
            .map(|id| glass_at(id, rect(0, 0, 64, 64)))
            .collect();
        for glass in &glasses {
            drop(blur_frame(&mut b, glass).expect("it fits"));
        }
        assert!(
            !reusable_next_frame(&mut b, &glasses[0]),
            "the least recently drawn went"
        );
        for glass in &glasses[1..] {
            assert!(reusable_next_frame(&mut b, glass), "{:?} stays", glass.id);
        }
    }

    /// Where an allocation of a frame's images fails, and how.
    #[derive(Copy, Clone, Debug)]
    enum Failing {
        /// The `n`-th (from 0) of three blur captures' images.
        Glass(usize),
        /// The chain's level `n` (from 1) of three.
        Level(u32),
        /// The image of a capture of this effect.
        Plain(BackdropEffect),
    }

    /// CP-M6-3 G4-2's table (J-4348 amended with G4-1): running out of memory for a blur's
    /// images, wherever it happens (a glass's capture first or in the middle, a level of the
    /// chain), is `BlurImages` (the caller drops the output's blur to its tint); a device loss
    /// there is `Gpu`, and so is running out for a copy's or an invert's capture (no blur to
    /// drop).
    #[test]
    fn the_blur_images_out_of_memory_is_told_apart_wherever_it_fails() {
        let oom = || GpuError::OutOfMemory {
            category: MemoryCategory::EffectCache,
        };
        let blur_images = |r: &Result<(), RenderError>| {
            matches!(
                r,
                Err(RenderError::BlurImages(GpuError::OutOfMemory { .. }))
            )
        };
        let gpu = |r: &Result<(), RenderError>, lost: bool| match r {
            Err(RenderError::Gpu(GpuError::DeviceLost)) => lost,
            Err(RenderError::Gpu(GpuError::OutOfMemory { .. })) => !lost,
            _ => false,
        };
        let filter = BlurFilter::new(4.0);
        let scene = size(640, 480);
        let table = [
            Failing::Glass(0),
            Failing::Glass(1),
            Failing::Level(1),
            Failing::Level(2),
            Failing::Plain(BackdropEffect::Copy),
            Failing::Plain(BackdropEffect::Invert),
        ];
        for failing in table {
            for lost in [false, true] {
                let error = || if lost { GpuError::DeviceLost } else { oom() };
                let mut b = Backdrops::<Fake>::empty();
                b.begin_frame();
                let r = match failing {
                    Failing::Glass(n) => {
                        let keys: Vec<BackdropKey> = (0..3)
                            .map(|i| {
                                let region = rect(10 + 100 * i, 10, 90 + 100 * i, 90);
                                b.reserve(
                                    Some(region),
                                    BackdropEffect::Blur(filter),
                                    BlurLayout::new(scene, region, &filter),
                                )
                            })
                            .collect();
                        let mut made = 0;
                        b.prepare_images(keys.iter(), |s| {
                            made += 1;
                            if made == n + 1 { Err(error()) } else { fake(s) }
                        })
                    }
                    Failing::Level(n) => {
                        let mut level = 0;
                        b.prepare_chain(scene, 3, |s| {
                            level += 1;
                            if level == n { Err(error()) } else { fake(s) }
                        })
                    }
                    Failing::Plain(effect) => {
                        let key = b.reserve(Some(rect(0, 0, 8, 8)), effect, None);
                        b.prepare_images([&key], |_| Err(error()))
                    }
                };
                let what = format!("{failing:?}, lost {lost}: {r:?}");
                match (failing, lost) {
                    (Failing::Plain(_), _) | (_, true) => assert!(gpu(&r, lost), "{what}"),
                    _ => assert!(blur_images(&r), "{what}"),
                }
            }
        }
    }
}
