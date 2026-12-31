// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations' text rasters, from the text worker to the GPU (m6-plan 3 の 36, 4.2
//! step 4, 4.9, 4.11; ADR-031 decisions 19, 27): the draw path asks for a run here and gets
//! the textures to sample, or nothing yet; it never shapes or rasterizes.
//!
//! | Level | Keyed by | Held by |
//! |---|---|---|
//! | shape | `koke_text::ShapeKey` (text, style, room, font epoch) → `ShapeId` | what the worker answered (bounded; older font epochs are dropped); a run that fits its room is keyed without one |
//! | CPU raster | `koke_text::RasterKey` (shape, scale, paint: the color or a text shadow's mask, subpixel offset) | `koke_text::RasterCache`: shared by reference, the unreferenced ones in an LRU |
//! | GPU raster | the same key | the renderer's generation ([`UiTextureStore`]): textures of the raster's row bands, shared by reference, the unreferenced ones in an LRU of their own budget; each texture counted in the census while the generation keeps it (a frame's pieces may hold it past the cache: judgment-log 145) |
//!
//! A text node's text shadows (m8-plan 3.1) are layers of its own ([`TextLayer`]): each a
//! holder of its node with a slot of its own, whose want is the text's with the mask's paint
//! (`koke_text::RasterPaint::Shadow`: a radius and a spread, no color, offset or blend), within
//! the same budgets. [`TextCache::shadow`] draws a mask only while its shape, scale and
//! subpixel offset are those of the raster the text draws now, all of it up (J-8428): the text
//! never waits for its shadow, and a shadow of another text is never drawn; one of another
//! radius or spread is drawn (with its own room) until the new one is up. A layer goes when
//! the decorations' looks no longer have it ([`TextCache::retain`]; J-8429): its references,
//! its request and its worker's slot ([`TextCache::take_cancelled`]) with it, and a late
//! result finds no holder. A mask the worker did not make for one raster's bounds is counted
//! ([`TextCache::shadows_dropped`]) and told once, by its window and size alone; its layer then
//! draws no shadow, not the mask of the radius before (judgment-log 145), and asks again only
//! once its want changes. Two layers of one radius share a mask whichever id the worker gave
//! their run (the GPU masks are found by their coverage and spec, judgment-log 145).
//!
//! A run that fits in its room is set and rasterized as without a room limit once a shape of
//! it told its natural width (J-4798): a box that springs wider or narrower while its text
//! fits (a frame that maximizes, a mark beside the title) keeps the raster it has instead of
//! asking for a raster of each frame's width.
//!
//! A [`TextHolder`] (a window's text node for a viewer: an output, the shares of the window's
//! frame at a scale, or one screenshot of the window, [`TextViewer`]) references the raster it
//! shows and
//! the one it waits for; a new want (a title changed, a box resized past what its text fits
//! in or moved to another quarter of a px, the output's scale changed) drops only its own
//! references, and so do
//! [`TextCache::forget_window`] (an unmap), [`TextCache::forget_output`] (an output gone)
//! and [`TextCache::retain`] (nodes gone): another holder of the same key keeps it. A holder
//! never draws a raster of another scale than its want's.
//!
//! The uploads go once a loop, in row bands of at most [`TextCacheLimits::band_bytes`],
//! within an [`UploadBudget`] that always lets one band through: a raster larger than the
//! budget goes up across loops ([`Uploaded::left`] says when the next loop is due), and is
//! drawn once all of it is up (the previous raster, or no text, until then).
//!
//! The referenced CPU rasters keep their bound where a raster comes in too (CP-M6-3 G3-5): a
//! worker's result or a raster taken back from the LRU that does not fit is not kept, and its
//! holder waits for room (asking nothing) until a release makes some; then it asks once more.
//!
//! The earlier text a holder draws until its own is up goes by the names it was asked under
//! ([`TextDraw::former`]; ADR-045: a share does not show a title a rule hides). It is let go of
//! once nothing more comes in its place (the worker stopped or made no raster of the new one, no
//! room on either level, a failed upload): an earlier title would stay for good, and a window
//! hidden for it.
//!
//! After a device loss ([`UiTextureStore::holds`] says no to a raster's textures), the raster
//! goes up again from its CPU copy at the next upload; the worker's results and the CPU
//! rasters are not of a GPU generation and stay (m6-plan 4.9).

pub(crate) mod measure;
pub(crate) mod worker;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use koke_geom::Scale120;
use koke_resource::census::{Census, CensusKey, Tracked};
use koke_text::{
    FontEpoch, Polled, RasterCache, RasterCacheLimits, RasterError, RasterKey, RasterPaint,
    RasterSpec, RasterUsage, ShadowSpec, ShapeId, ShapeKey, ShapeMetrics, SlotKey, TextRaster,
    TextRequest, TextStyle, Usage,
};
use koke_ui::NodeId;

use crate::capture::SharedNames;
use crate::input::OutputId;
use crate::wm::WindowId;

/// The GPU textures of the text rasters the cache holds (one per row band).
pub(crate) const UI_TEXT_TEXTURES: CensusKey = CensusKey::new("gpu.image.ui_text");
/// The CPU rasters' bytes (one entry while there is any).
pub(crate) const UI_TEXT_RASTER_BYTES: CensusKey = CensusKey::new("ui.text.raster_bytes");
/// The GPU textures of the text shadows' masks the cache holds (one per row band; m8-plan
/// 3.1, J-8404).
pub(crate) const UI_TEXT_SHADOW_TEXTURES: CensusKey = CensusKey::new("gpu.image.ui_text_shadow");
/// The text shadows' masks' CPU bytes (one entry while there is any).
pub(crate) const UI_TEXT_SHADOW_RASTER_BYTES: CensusKey =
    CensusKey::new("ui.text.shadow_raster_bytes");

/// The renderer's generation as the UI's textures see it (ADR-031 decision 27): it makes
/// textures of premultiplied pixels and tells its own from those of another generation.
pub(crate) trait UiTextureStore {
    /// Its handle of a texture (keeps no GPU object alive: ADR-021).
    type Texture: Clone;
    /// Why an upload failed.
    type Error: std::fmt::Display;

    /// A texture of `width × height` premultiplied RGBA8 `pixels`, rows top to bottom,
    /// counted by `counted` for as long as the store keeps it (past its last handle until the
    /// store lets go of it: judgment-log 145).
    fn upload(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        counted: Tracked,
    ) -> Result<Self::Texture, Self::Error>;

    /// As [`upload`](Self::upload), a mask of one byte a pixel, `coverage`: its texture draws
    /// as white premultiplied by it. A store without such textures takes the pixels that the
    /// mask stands for.
    fn upload_mask(
        &mut self,
        width: u32,
        height: u32,
        coverage: &[u8],
        counted: Tracked,
    ) -> Result<Self::Texture, Self::Error> {
        let pixels: Vec<u8> = coverage.iter().flat_map(|&a| [a; 4]).collect();
        self.upload(width, height, &pixels, counted)
    }

    /// A stable identity if all live handles stay valid until the entire store changes.
    /// Stores with individual invalidations keep the per-band checks.
    fn generation(&self) -> Option<std::rc::Weak<()>> {
        None
    }

    /// Whether `texture` is of this generation (it draws), not of an earlier one.
    fn holds(&self, texture: &Self::Texture) -> bool;
}

/// Who draws a run: a window's text node for one viewer (J-4148: two outputs of one scale
/// may place it at two quarters of a px, each drawing its own raster), one of its layers.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TextHolder {
    /// The window (its [`slot_owner`] owns its requests).
    pub(crate) window: WindowId,
    /// The node.
    pub(crate) node: NodeId,
    /// Whose frames draw it.
    pub(crate) viewer: TextViewer,
    /// Which of the node's rasters.
    pub(crate) layer: TextLayer,
}

/// Whose frames draw a window's texts: an output's, the shares of the window's frame at a
/// scale (judgment-log 144.7: a share's texts are its own, so that a share and the screen,
/// which ask at other times, never replace each other's pending raster; a raster of the same
/// key is still one), or one screenshot of the window (judgment-log 149.5).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum TextViewer {
    /// The output's frames.
    Output(OutputId),
    /// The shares of the window's frame at the scale.
    Share(Scale120),
    /// A screenshot of the window.
    Shot(ShotViewer),
}

/// A screenshot of a window as a viewer of its texts: its holders are its own, fresh for each
/// shot and let go of their raster when what they ask changes (so that a text it has not drawn
/// yet is one not up, never an earlier raster), and go once the shot is drawn or ends
/// (`UiPaint::forget_shot_texts`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ShotViewer {
    /// The shot's own number (kokeWM's count, not its ticket).
    pub(crate) shot: u64,
    /// Whether its shapes' shadows are drawn (a text's shadow always is).
    pub(crate) shadows: bool,
}

/// Which raster of a text node a holder draws (m8-plan 3.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum TextLayer {
    /// Its glyphs.
    Glyphs,
    /// The mask of its text shadow of this index.
    Shadow(u8),
}

/// What a holder wants drawn: a run set within its room and rasterized as `spec` says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextWant {
    /// The text.
    pub(crate) text: String,
    /// Its style.
    pub(crate) style: TextStyle,
    /// Its room, logical px.
    pub(crate) room: f32,
    /// The raster: scale, color, subpixel offset (0..=3).
    pub(crate) spec: RasterSpec,
}

impl TextWant {
    /// Whether it is of the run `other` is of, whatever their rasters.
    fn is_of_run_of(&self, other: &Self) -> bool {
        self.text == other.text && self.style == other.style && self.room == other.room
    }
}

/// What asks for a run: a [`TextWant`], or what one is made of, which a frame that asks for
/// what its holder has already only compares.
pub(crate) trait TextAsk {
    /// Whether `held` is the want it makes.
    fn is(&self, held: &TextWant) -> bool;

    /// The want it makes.
    fn want(&self) -> TextWant;

    /// The names that count for its text, if it is of a window's decoration.
    fn under(&self) -> Option<&SharedNames> {
        None
    }
}

impl TextAsk for TextWant {
    fn is(&self, held: &TextWant) -> bool {
        self == held
    }

    fn want(&self) -> TextWant {
        self.clone()
    }
}

/// A raster to draw: its textures by row band, top to bottom.
#[derive(Clone, Debug)]
pub(crate) struct TextDraw<T> {
    /// What it is a raster of.
    pub(crate) key: RasterKey,
    /// Its size, physical px.
    pub(crate) size: (u32, u32),
    /// The room around the run's box on each side, physical px (a text shadow's mask's own:
    /// `koke_text::TextRaster::pad_px`; 0 for the glyphs).
    pub(crate) pad: u32,
    /// Each band's texture, first row and rows.
    pub(crate) bands: Vec<(T, u32, u32)>,
    /// The names it was asked under, if it is of an earlier text than the holder's want.
    pub(crate) former: Option<SharedNames>,
}

/// The bounds of a [`TextCache`] (m6-plan 4.11; values inferred).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TextCacheLimits {
    /// The CPU rasters'.
    pub(crate) cpu: RasterCacheLimits,
    /// The unreferenced GPU rasters' bytes: the least recently released go past it.
    pub(crate) gpu_lru_bytes: usize,
    /// The most unreferenced GPU rasters, whatever their bytes: each one's textures cost the
    /// driver's objects besides their texels (J-4799).
    pub(crate) gpu_lru_count: usize,
    /// The referenced GPU rasters' bytes: past it, no new raster goes up (its text is drawn
    /// without it).
    pub(crate) gpu_in_use_bytes: usize,
    /// The most bytes of one upload (a row band; at least one row).
    pub(crate) band_bytes: usize,
    /// The most shapes known.
    pub(crate) shapes: usize,
}

impl Default for TextCacheLimits {
    fn default() -> Self {
        Self {
            // High-frequency titles can fill the idle cache in seconds. Keep the
            // working set of visible text independent of the idle budget.
            cpu: RasterCacheLimits {
                lru_bytes: 4 << 20,
                ..RasterCacheLimits::default()
            },
            gpu_lru_bytes: 32 << 20,
            gpu_lru_count: 128,
            gpu_in_use_bytes: 128 << 20,
            band_bytes: UploadBudget::PER_LOOP,
            shapes: 4096,
        }
    }
}

/// One loop's upload bytes (m6-plan 4.11): what is left of them; the first upload of a loop
/// always passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UploadBudget {
    left: usize,
    used: bool,
}

impl UploadBudget {
    /// One loop's bytes (M6 P0 8.3: 1 MiB, about 0.25 ms of copying).
    pub(crate) const PER_LOOP: usize = 1 << 20;

    /// A budget of `bytes`.
    pub(crate) fn new(bytes: usize) -> Self {
        Self {
            left: bytes,
            used: false,
        }
    }

    /// A loop's budget.
    pub(crate) fn per_loop() -> Self {
        Self::new(Self::PER_LOOP)
    }

    /// Takes `bytes` if they are left, or if nothing was taken yet.
    pub(crate) fn take(&mut self, bytes: usize) -> bool {
        if self.used && bytes > self.left {
            return false;
        }
        self.left = self.left.saturating_sub(bytes);
        self.used = true;
        true
    }
}

/// What a [`TextCache`] holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextCacheUsage {
    /// Holders.
    pub(crate) holders: usize,
    /// Shapes known.
    pub(crate) shapes: usize,
    /// CPU rasters.
    pub(crate) cpu: RasterUsage,
    /// Referenced GPU rasters (their bytes, whole or still going up).
    pub(crate) gpu_in_use: Usage,
    /// Unreferenced GPU rasters, whole.
    pub(crate) gpu_lru: Usage,
    /// GPU rasters not all up yet.
    pub(crate) uploading: usize,
}

/// What one [`TextCache::upload`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Uploaded {
    /// The bytes it uploaded.
    pub(crate) bytes: usize,
    /// The rasters that are all up now (their holders draw something new: damage).
    pub(crate) completed: usize,
    /// The rasters found of an earlier generation, to go up again.
    pub(crate) stale: usize,
    /// Bands are left that the next loop's budget takes (a raster held back by the
    /// referenced GPU rasters' bound, or by a failed upload, is not counted).
    pub(crate) left: bool,
    /// A holder no longer draws the earlier text it drew: the outputs are to draw again.
    pub(crate) unshown: bool,
}

#[derive(Debug)]
struct Holding {
    want: TextWant,
    /// The names that count for the want's text.
    under: Option<SharedNames>,
    /// Those of `want` under the cache's font epoch.
    keys: ShapeKeys,
    slot: SlotKey,
    asked: bool,
    /// Its result did not fit within the referenced CPU rasters' bound: it asks again once a
    /// release makes room.
    waits_for_room: bool,
    /// The raster drawn (referenced on both levels).
    shown: Option<RasterKey>,
    /// What the raster drawn is of, while that is another text than the want's.
    former: Option<Former>,
    /// The raster of the want, going up (referenced on both levels).
    pending: Option<RasterKey>,
}

/// An earlier text a holder still draws.
#[derive(Debug)]
struct Former {
    text: String,
    /// The names it was last asked under.
    under: Option<SharedNames>,
}

impl Holding {
    /// The want is `want` from now on, which goes by the names `under`; the one before.
    fn wants(&mut self, want: TextWant, under: Option<&SharedNames>) -> TextWant {
        let was = std::mem::replace(&mut self.want, want);
        let was_under = std::mem::replace(&mut self.under, under.cloned());
        if self.shown.is_some() && self.former.is_none() && was.text != self.want.text {
            self.former = Some(Former {
                text: was.text.clone(),
                under: was_under,
            });
        }
        self.former.take_if(|former| former.text == self.want.text);
        was
    }

    /// The holder asks for its want at its next draw.
    fn ask_again(&mut self) {
        self.asked = false;
        self.waits_for_room = false;
    }
}

/// A shape the worker answered: its id, the run's natural width (logical px), and whether
/// the run fits in the room it was set in (its glyphs are the whole run's, uncut).
#[derive(Clone, Copy, Debug)]
struct Learned {
    id: ShapeId,
    natural: f32,
    fits: bool,
}

/// The shapes a want may be set as under one font epoch, kept with it: a key hashes its text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ShapeKeys {
    /// Without a room limit.
    whole: Arc<ShapeKey>,
    /// Within the want's room.
    within: Arc<ShapeKey>,
}

impl ShapeKeys {
    fn new(want: &TextWant, epoch: FontEpoch) -> Self {
        let within = ShapeKey::new(&want.text, &want.style, want.room, epoch);
        Self {
            whole: Arc::new(within.unbounded()),
            within: Arc::new(within),
        }
    }

    /// The shape a want of these keys within `room` is set as, and the room it is asked
    /// within: without a room limit when a shape of its run told a natural width that fits its
    /// room (J-4798), else its room.
    fn set_within(&self, room: f32, shapes: &HashMap<ShapeKey, Learned>) -> (&Arc<ShapeKey>, f32) {
        match shapes.get(&*self.whole) {
            Some(learned) if learned.natural <= room => (&self.whole, f32::INFINITY),
            _ => (&self.within, room),
        }
    }

    /// The coverage ([`coverage_of`]) of the shape of `key`, one of these, that `fits` its room
    /// or not.
    fn coverage(&self, key: &Arc<ShapeKey>, fits: bool) -> Arc<ShapeKey> {
        Arc::clone(if fits { &self.whole } else { key })
    }
}

/// The coverage a raster is of (m8-plan 3.1, J-8428): the run's text, style and font epoch,
/// and its cut, as the key of the shape that sets it (a run that fits in its room: its whole
/// shape's, whatever room it was asked in and whichever id the worker gave it).
fn coverage_of(key: &ShapeKey, fits: bool) -> Arc<ShapeKey> {
    Arc::new(if fits { key.unbounded() } else { key.clone() })
}

/// What a text shadow's mask is of (judgment-log 145): its run's coverage ([`coverage_of`]) and
/// its spec (the scale, the subpixel offset, the radius and the spread). Two masks of one are
/// the same pixels, whichever shape id the worker gave the run (a run that fits its room is
/// given one asked within it, and another asked without: J-4798).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MaskOf {
    coverage: Arc<ShapeKey>,
    spec: RasterSpec,
}

#[derive(Debug)]
struct Band<T> {
    texture: T,
    y: u32,
    rows: u32,
}

#[derive(Debug)]
struct GpuRaster<T> {
    /// The run's coverage ([`coverage_of`]).
    coverage: Arc<ShapeKey>,
    size: (u32, u32),
    pad: u32,
    bytes: usize,
    /// The pixels, until all of them are up.
    pixels: Option<Arc<TextRaster>>,
    bands: Vec<Band<T>>,
    next_row: u32,
    refs: u32,
    released: u64,
}

impl<T> GpuRaster<T> {
    fn is_whole(&self) -> bool {
        self.pixels.is_none() && !self.bands.is_empty()
    }
}

/// The decorations' text rasters on their way to the GPU (the module's table). `T` is the
/// renderer's texture handle ([`UiTextureStore::Texture`]).
pub(crate) struct TextCache<T> {
    limits: TextCacheLimits,
    census: Census,
    epoch: FontEpoch,
    shapes: HashMap<ShapeKey, Learned>,
    shape_order: VecDeque<ShapeKey>,
    rasters: RasterCache,
    generation: Option<std::rc::Weak<()>>,
    gpu: HashMap<RasterKey, GpuRaster<T>>,
    /// The GPU rasters of the text shadows' masks by what they are of ([`MaskOf`]).
    masks: HashMap<MaskOf, RasterKey>,
    gpu_in_use: Usage,
    gpu_lru: Usage,
    /// The rasters not all up yet that a holder references, once each, in the order they came.
    uploads: VecDeque<RasterKey>,
    holders: HashMap<TextHolder, Holding>,
    slots: HashMap<SlotKey, TextHolder>,
    next_run: u32,
    asks: Vec<(SlotKey, TextRequest)>,
    clock: u64,
    raster_bytes: Option<Tracked>,
    counted_bytes: u64,
    shadow_bytes: Option<Tracked>,
    counted_shadow_bytes: u64,
    /// The slots of the holders let go of, for the worker to cancel.
    cancelled: Vec<SlotKey>,
    /// The text shadows' masks the worker did not make for one raster's bounds.
    shadows_dropped: u64,
    /// An upload failed since the last one that did not (told once a streak).
    failing: bool,
    /// The rasters of an earlier generation going up again, until all are (told then).
    renewal: Option<Renewal>,
}

/// The rasters found of an earlier generation after a device rebuild, on their way up again
/// (m6-s11 2's s11-edges): one INFO once each one shown is up or gone.
#[derive(Debug, Default)]
struct Renewal {
    /// The rasters a holder still shows, not all up yet.
    waiting: std::collections::HashSet<RasterKey>,
    /// Those all up again.
    up: usize,
    /// Those let go instead (no holder showed them, or they went before they were up).
    dropped: usize,
}

impl<T: Clone> std::fmt::Debug for TextCache<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextCache")
            .field("usage", &self.usage())
            .finish_non_exhaustive()
    }
}

impl<T: Clone> TextCache<T> {
    /// An empty cache whose GPU textures and CPU bytes are counted in `census`.
    pub(crate) fn new(census: &Census, limits: TextCacheLimits) -> Self {
        Self {
            limits,
            census: census.clone(),
            epoch: FontEpoch::NONE,
            shapes: HashMap::new(),
            shape_order: VecDeque::new(),
            rasters: RasterCache::new(limits.cpu),
            generation: None,
            gpu: HashMap::new(),
            masks: HashMap::new(),
            gpu_in_use: Usage::default(),
            gpu_lru: Usage::default(),
            uploads: VecDeque::new(),
            holders: HashMap::new(),
            slots: HashMap::new(),
            next_run: 0,
            asks: Vec::new(),
            clock: 0,
            raster_bytes: None,
            counted_bytes: 0,
            shadow_bytes: None,
            counted_shadow_bytes: 0,
            cancelled: Vec::new(),
            shadows_dropped: 0,
            failing: false,
            renewal: None,
        }
    }

    /// What `holder` draws of `want` now: the want's raster once all of it is up in
    /// `store`'s generation, else the holder's previous raster (of the want's scale) if it
    /// is, else nothing. Asks the worker ([`Self::take_requests`]) for what is not known,
    /// unless the referenced CPU rasters are past their bound.
    pub(crate) fn text<S>(
        &mut self,
        holder: TextHolder,
        want: &impl TextAsk,
        store: &S,
    ) -> Option<TextDraw<T>>
    where
        S: UiTextureStore<Texture = T>,
    {
        self.hold(holder, want);
        let shown = self.settle(holder, store)?;
        self.drawable(holder, &shown, store)
    }

    /// Follows what `holder` wants: takes up its raster or asks the worker for it, and shows
    /// the one that is up. Returns the raster it shows, which may be of an earlier generation.
    fn settle<S>(&mut self, holder: TextHolder, store: &S) -> Option<RasterKey>
    where
        S: UiTextureStore<Texture = T>,
    {
        let holding = &self.holders[&holder];
        let spec = holding.want.spec;
        let (shape_key, room) = holding.keys.set_within(holding.want.room, &self.shapes);
        let target = self.shapes.get(&**shape_key).map(|learned| {
            let mask = MaskOf {
                coverage: holding.keys.coverage(shape_key, learned.fits),
                spec,
            };
            let masked = match spec.paint {
                RasterPaint::Shadow(_) => self.masks.get(&mask).copied(),
                RasterPaint::Color(_) => None,
            };
            let key = masked.unwrap_or(RasterKey {
                shape: learned.id,
                spec,
            });
            (key, mask.coverage)
        });
        let (shown, pending, asked) = (holding.shown, holding.pending, holding.asked);
        match target {
            Some((key, _)) if shown == Some(key) || pending == Some(key) => {}
            Some((key, coverage)) => match self.rasters.try_acquire(&key) {
                Ok(Some(pixels)) => {
                    self.set_pending(holder, Some(key));
                    self.gpu_acquire(key, pixels, coverage);
                }
                Ok(None) if !asked => self.ask(holder, room),
                Ok(None) => {}
                Err(_) => {
                    self.wait_for_room(holder);
                    self.let_go_former(holder);
                }
            },
            None if !asked => self.ask(holder, room),
            None => {}
        }
        if let Some(key) = self.holders[&holder].pending
            && self.is_up(&key, store)
        {
            let holding = self.holders.get_mut(&holder).expect("held");
            let old = holding.shown.replace(key);
            holding.pending = None;
            holding.former = None;
            if let Some(old) = old {
                self.release(old);
            }
        }
        self.sync_census();
        self.holders[&holder].shown
    }

    /// What the text shadow `index` of `text`'s node (its layer [`TextLayer::Shadow`]) draws
    /// now, of the mask `spec` of `want` (`text`'s want, its paint aside): the shadow's mask
    /// once all of it is up, while it is of the raster `text` draws now ([`Self::text`]'s:
    /// its shape, scale and subpixel offset), else nothing (J-8428). Asks for the mask as
    /// [`Self::text`] asks for a run, whether the text draws yet or not.
    pub(crate) fn shadow<S>(
        &mut self,
        text: TextHolder,
        want: &impl TextAsk,
        index: u8,
        spec: ShadowSpec,
        store: &S,
    ) -> Option<TextDraw<T>>
    where
        S: UiTextureStore<Texture = T>,
    {
        self.hold(text, want);
        let shown = self.settle(text, store);
        let shown = shown.filter(|key| self.is_up(key, store));
        let layer = TextHolder {
            layer: TextLayer::Shadow(index),
            ..text
        };
        self.hold_mask(layer, text, spec);
        let mask = self.settle(layer, store)?;
        let drawn = self.drawable(text, &mask, store)?;
        (self.coverage(&mask) == self.coverage(&shown?)).then_some(drawn)
    }

    /// Keeps `layer` with the mask `spec` of the run `text` holds, as [`Self::hold`].
    fn hold_mask(&mut self, layer: TextHolder, text: TextHolder, spec: ShadowSpec) {
        let run = &self.holders[&text].want;
        let spec = RasterSpec {
            paint: RasterPaint::Shadow(spec),
            ..run.spec
        };
        let held = self.holders.get(&layer).map(|holding| &holding.want);
        if held.is_some_and(|held| held.spec == spec && held.is_of_run_of(run)) {
            return;
        }
        let mask = TextWant {
            spec,
            ..run.clone()
        };
        self.hold(layer, &mask);
    }

    /// What `key`'s raster covers, as a text shadow's mask and its text compare (J-8428): the
    /// run's coverage ([`coverage_of`]), the scale and the subpixel offset.
    pub(crate) fn coverage(&self, key: &RasterKey) -> Option<(&ShapeKey, Scale120, u8)> {
        let entry = self.gpu.get(key)?;
        Some((&entry.coverage, key.spec.scale, key.spec.subpixel_x))
    }

    /// Whether anything was asked of the worker since the last [`Self::take_requests`].
    #[cfg(test)]
    pub(crate) fn has_requests(&self) -> bool {
        !self.asks.is_empty()
    }

    /// The requests for the worker since the last call (each a slot's latest).
    pub(crate) fn take_requests(&mut self) -> Vec<(SlotKey, TextRequest)> {
        std::mem::take(&mut self.asks)
    }

    /// Takes what a worker's poll brought: newer fonts (every holder asks again), dropped
    /// requests (asked again), and results, whose rasters go to their holders if they are
    /// still what they want (else to the LRU, for whoever wants them next). Whether a holder
    /// no longer draws what it drew (a mask past one raster's bounds let go of the mask before
    /// it): its outputs are to draw again.
    pub(crate) fn take_results(&mut self, polled: Polled) -> bool {
        let mut unshown = false;
        if let Some(fonts) = polled.fonts
            && fonts.epoch > self.epoch
        {
            let first = self.epoch == FontEpoch::NONE;
            self.epoch = fonts.epoch;
            let epoch = self.epoch;
            self.shapes.retain(|key, _| key.epoch() == epoch);
            self.shape_order.retain(|key| key.epoch() == epoch);
            for holding in self.holders.values_mut() {
                holding.keys = ShapeKeys::new(&holding.want, epoch);
            }
            // Requests made before the first fonts loaded are answered under them.
            if !first {
                self.holders.values_mut().for_each(Holding::ask_again);
            }
        }
        for slot in polled.dropped {
            if let Some(holding) = self.slots.get(&slot).and_then(|h| self.holders.get_mut(h)) {
                holding.ask_again();
                // It asks again as it is next drawn: with nothing else to draw it for, the
                // earlier text would stay.
                unshown |= holding.former.is_some();
            }
        }
        for result in polled.results {
            if result.key.epoch() == self.epoch {
                self.learn(&result.key, &result.metrics);
            }
            // A run that fits in the room it was asked within is the run's whole shape, which
            // its holder may want by now (learned from another holder's answer meanwhile).
            let fits =
                !result.metrics.ellipsized && result.metrics.width >= result.metrics.natural_width;
            if let Some(RasterError::PastBounds { width, height }) = result.not_made {
                self.shadow_dropped(result.slot, width, height);
                unshown |= self.let_go_past_bounds(result.slot, &result.key, fits);
            }
            let Some((key, raster)) = result.raster else {
                unshown |= self.let_go_unmade(result.slot, &result.key, fits);
                continue;
            };
            let holder = self.slots.get(&result.slot).copied().filter(|holder| {
                let holding = &self.holders[holder];
                holding.want.spec == key.spec
                    && self.is_of(holding, &result.key, fits)
                    && holding.shown != Some(key)
                    && holding.pending != Some(key)
            });
            match (holder, self.rasters.try_insert(key, raster)) {
                (Some(holder), Ok(pixels)) => {
                    self.set_pending(holder, Some(key));
                    self.gpu_acquire(key, pixels, coverage_of(&result.key, fits));
                }
                // Past the referenced rasters' bound: not kept; asked again once there is room.
                (Some(holder), Err(_)) => {
                    self.wait_for_room(holder);
                    unshown |= self.let_go_former(holder);
                }
                // Already held, or no longer wanted: the LRU keeps it for whoever wants it.
                (None, Ok(_)) => self.rasters.release(&key),
                (None, Err(_)) => {}
            }
        }
        self.sync_census();
        unshown
    }

    /// Whether a shape of `key` (one that `fits` its room or not) is of the run `holding` wants:
    /// asked within its room, as it is set now, or (fitting) as its whole shape.
    fn is_of(&self, holding: &Holding, key: &ShapeKey, fits: bool) -> bool {
        let (wanted, _) = (holding.keys).set_within(holding.want.room, &self.shapes);
        *holding.keys.within == *key || **wanted == *key || (fits && **wanted == key.unbounded())
    }

    /// Lets go of the earlier text `holder` draws, if it does: nothing comes in its place.
    fn let_go_former(&mut self, holder: TextHolder) -> bool {
        let Some(holding) = self.holders.get_mut(&holder) else {
            return false;
        };
        if holding.former.take().is_none() {
            return false;
        }
        if let Some(shown) = holding.shown.take() {
            self.release(shown);
        }
        true
    }

    /// No worker answers any more: every holder lets go of the earlier text it draws. Whether
    /// one did.
    pub(crate) fn unanswered(&mut self) -> bool {
        self.let_go_formers(|_, _| true)
    }

    /// The holders `of` says of this cache let go of the earlier text they draw; whether one did.
    fn let_go_formers(&mut self, of: impl Fn(&Self, &Holding) -> bool) -> bool {
        let gone: Vec<TextHolder> = (self.holders.iter())
            .filter(|(_, holding)| holding.former.is_some() && of(self, holding))
            .map(|(holder, _)| *holder)
            .collect();
        for holder in &gone {
            self.let_go_former(*holder);
        }
        !gone.is_empty()
    }

    /// The worker made no raster for `slot`'s request of the shape `key`: its holder, if that is
    /// what it wants, lets go of the earlier text it draws. Whether it drew one.
    fn let_go_unmade(&mut self, slot: SlotKey, key: &ShapeKey, fits: bool) -> bool {
        let Some(holder) = self.slots.get(&slot).copied() else {
            return false;
        };
        let holding = &self.holders[&holder];
        holding.asked && self.is_of(holding, key, fits) && self.let_go_former(holder)
    }

    /// The worker made no mask past one raster's bounds for `slot`'s request of the shape
    /// `key`: its holder, if that request was of its want (its latest ask, made since the want
    /// last changed: the worker answers a slot's latest request alone), lets go of the mask it
    /// draws and of the one it waits for (judgment-log 145: a shadow of another radius is drawn
    /// only until the new one is up, and this one never is), asking nothing until its want
    /// changes. Whether it drew one.
    fn let_go_past_bounds(&mut self, slot: SlotKey, key: &ShapeKey, fits: bool) -> bool {
        let Some(holder) = self.slots.get(&slot).copied() else {
            return false;
        };
        let holding = &self.holders[&holder];
        if !holding.asked
            || holding.waits_for_room
            || !matches!(holding.want.spec.paint, RasterPaint::Shadow(_))
            || !self.is_of(holding, key, fits)
        {
            return false;
        }
        let holding = self.holders.get_mut(&holder).expect("held");
        let (shown, pending) = (holding.shown.take(), holding.pending.take());
        holding.former = None;
        for gone in [shown, pending].into_iter().flatten() {
            self.release(gone);
        }
        shown.is_some()
    }

    /// Uploads within `budget` into `store`'s generation, in row bands: first the rasters
    /// found of an earlier generation are made to go up again from their CPU copies.
    pub(crate) fn upload<S>(&mut self, store: &mut S, budget: &mut UploadBudget) -> Uploaded
    where
        S: UiTextureStore<Texture = T>,
    {
        let generation = store.generation();
        let unchanged = generation
            .as_ref()
            .zip(self.generation.as_ref())
            .is_some_and(|(now, last)| now.ptr_eq(last));
        let stale = if unchanged {
            0
        } else {
            self.renew_stale(store)
        };
        self.generation = generation;
        let mut done = Uploaded {
            stale,
            ..Uploaded::default()
        };
        if self.uploads.is_empty() {
            self.tell_renewal();
            return done;
        }
        let mut resident: usize = self
            .gpu
            .values()
            .filter(|e| e.refs > 0 && !e.bands.is_empty())
            .map(|e| e.bytes)
            .sum();
        let mut held_back = false;
        while let Some(&key) = self.uploads.front() {
            let Some(entry) = self.gpu.get_mut(&key) else {
                self.uploads.pop_front();
                continue;
            };
            let Some(pixels) = entry.pixels.clone() else {
                self.uploads.pop_front();
                continue;
            };
            if entry.next_row == 0
                && resident > 0
                && resident + entry.bytes > self.limits.gpu_in_use_bytes
            {
                // Past the referenced textures' bound: nothing new goes up (its text is drawn
                // without it) until others are released; one alone always does.
                done.left = false;
                held_back = true;
                break;
            }
            let (width, height) = pixels.size_px();
            let row = pixels.row_bytes();
            let rows = (self.limits.band_bytes / row).max(1) as u32;
            let rows = rows.min(height - entry.next_row);
            let start = entry.next_row as usize * row;
            let band = &pixels.pixels()[start..start + rows as usize * row];
            if !budget.take(band.len()) {
                done.left = true;
                break;
            }
            let counted = self
                .census
                .track_bytes(textures_of(&key), band.len() as u64);
            let uploaded = match key.spec.paint {
                RasterPaint::Color(_) => store.upload(width, rows, band, counted),
                RasterPaint::Shadow(_) => store.upload_mask(width, rows, band, counted),
            };
            match uploaded {
                Ok(texture) => {
                    self.failing = false;
                    entry.bands.push(Band {
                        texture,
                        y: entry.next_row,
                        rows,
                    });
                    if entry.next_row == 0 {
                        resident += entry.bytes;
                    }
                    entry.next_row += rows;
                    done.bytes += band.len();
                    if entry.next_row == height {
                        entry.pixels = None;
                        done.completed += 1;
                        self.uploads.pop_front();
                        if let Some(renewal) = self.renewal.as_mut()
                            && renewal.waiting.remove(&key)
                        {
                            renewal.up += 1;
                        }
                    }
                }
                Err(e) => {
                    done.left = false;
                    held_back = true;
                    // Told once until one goes up again (a lost device fails every loop
                    // until the rebuild).
                    if std::mem::replace(&mut self.failing, true) {
                        tracing::debug!("a text raster's upload failed again: {e}");
                    } else {
                        tracing::warn!("a text raster's upload failed (tried again later): {e}");
                    }
                    break;
                }
            }
        }
        self.tell_renewal();
        if held_back {
            done.unshown = self.let_go_formers(|cache, holding| {
                let pending = holding.pending.and_then(|key| cache.gpu.get(&key));
                pending.is_some_and(|raster| !raster.is_whole())
            });
            // What they let go of may be the room the rest waited for.
            done.left = done.unshown;
        }
        done
    }

    /// Tells the renewal after a device rebuild once each raster shown then is up again, or
    /// went before it was.
    fn tell_renewal(&mut self) {
        let gpu = &self.gpu;
        let Some(renewal) = self.renewal.as_mut() else {
            return;
        };
        let waiting = renewal.waiting.len();
        renewal.waiting.retain(|key| gpu.contains_key(key));
        renewal.dropped += waiting - renewal.waiting.len();
        if renewal.waiting.is_empty() {
            tracing::info!(
                rasters = renewal.up,
                dropped = renewal.dropped,
                "the decorations' text rasters went up again after a device rebuild"
            );
            self.renewal = None;
        }
    }

    /// Drops every holder of `window` (unmapped); the worker cancels its requests by
    /// [`slot_owner`] (`TextWorker::cancel_owner`).
    pub(crate) fn forget_window(&mut self, window: WindowId) {
        self.retain(|holder| holder.window != window);
    }

    /// Drops every holder on `output` (it went).
    pub(crate) fn forget_output(&mut self, output: OutputId) {
        self.retain(|holder| holder.viewer != TextViewer::Output(output));
    }

    /// Keeps the holders that `keep` says (the others' nodes are gone).
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&TextHolder) -> bool) {
        let gone: Vec<TextHolder> = self
            .holders
            .keys()
            .filter(|holder| !keep(holder))
            .copied()
            .collect();
        for holder in gone {
            if let Some(holding) = self.holders.remove(&holder) {
                self.slots.remove(&holding.slot);
                self.asks.retain(|(slot, _)| *slot != holding.slot);
                if holding.asked {
                    self.cancelled.push(holding.slot);
                }
                for key in [holding.shown, holding.pending].into_iter().flatten() {
                    self.release(key);
                }
            }
        }
        self.sync_census();
    }

    /// The slots of the holders let go of since the last call (their requests may be with
    /// the worker: `TextWorker::cancel`).
    pub(crate) fn take_cancelled(&mut self) -> Vec<SlotKey> {
        std::mem::take(&mut self.cancelled)
    }

    /// The text shadows' masks the worker did not make for one raster's bounds, so far
    /// (`kokectl debug ui`).
    pub(crate) fn shadows_dropped(&self) -> u64 {
        self.shadows_dropped
    }

    /// What the cache holds.
    pub(crate) fn usage(&self) -> TextCacheUsage {
        TextCacheUsage {
            holders: self.holders.len(),
            shapes: self.shapes.len(),
            cpu: self.rasters.usage(),
            gpu_in_use: self.gpu_in_use,
            gpu_lru: self.gpu_lru,
            uploading: self.gpu.values().filter(|e| e.pixels.is_some()).count(),
        }
    }

    /// Keeps `holder` with `want`: a new holder gets a slot of its own; a changed want
    /// drops the raster it was waiting for and asks again, and one of another scale drops
    /// the raster shown too (it would draw at the wrong size), as does a shot's holder on any
    /// change (a shot draws no earlier text: SHOT-A#3).
    fn hold(&mut self, holder: TextHolder, ask: &impl TextAsk) {
        let mut held = self.holders.get_mut(&holder);
        if let Some(holding) = held.as_mut().filter(|holding| ask.is(&holding.want)) {
            holding.under = ask.under().cloned();
            return;
        }
        let want = ask.want();
        let keys = ShapeKeys::new(&want, self.epoch);
        if let Some(holding) = held {
            let was = holding.wants(want, ask.under());
            let were = std::mem::replace(&mut holding.keys, keys);
            let want = &holding.want;
            if was.spec == want.spec
                && were.set_within(was.room, &self.shapes)
                    == holding.keys.set_within(want.room, &self.shapes)
            {
                // Another room the run fits in as well: the same shape and raster (J-4798).
                return;
            }
            let rescaled = was.spec.scale != want.spec.scale;
            holding.ask_again();
            let stale = rescaled || matches!(holder.viewer, TextViewer::Shot(_));
            let dropped = if stale {
                holding.former = None;
                holding.shown.take()
            } else {
                None
            };
            self.set_pending(holder, None);
            if let Some(old) = dropped {
                self.release(old);
            }
            return;
        }
        let slot = SlotKey {
            owner: slot_owner(holder.window),
            run: self.next_run,
        };
        self.next_run = self.next_run.wrapping_add(1);
        self.slots.insert(slot, holder);
        self.holders.insert(
            holder,
            Holding {
                want,
                under: ask.under().cloned(),
                keys,
                slot,
                asked: false,
                waits_for_room: false,
                shown: None,
                former: None,
                pending: None,
            },
        );
    }

    /// Asks the worker for what `holder` wants, set within `room`.
    fn ask(&mut self, holder: TextHolder, room: f32) {
        if !self.rasters.has_room() {
            self.let_go_former(holder);
        }
        if !self.rasters.has_room() {
            return;
        }
        let Some(holding) = self.holders.get_mut(&holder) else {
            return;
        };
        holding.asked = true;
        let (slot, want) = (holding.slot, &holding.want);
        self.asks.retain(|(s, _)| *s != slot);
        self.asks.push((
            slot,
            TextRequest {
                text: want.text.clone(),
                style: want.style.clone(),
                max_width: room,
                raster: Some(want.spec),
            },
        ));
    }

    /// Sets the raster `holder` waits for, releasing the one it waited for.
    fn set_pending(&mut self, holder: TextHolder, key: Option<RasterKey>) {
        let Some(holding) = self.holders.get_mut(&holder) else {
            return;
        };
        let old = std::mem::replace(&mut holding.pending, key);
        if let Some(old) = old
            && Some(old) != key
            && holding.shown != Some(old)
        {
            self.release(old);
        }
    }

    /// Learns the shape the worker answered for `key`; a run that fits in the room is also
    /// learned as without a room limit (its shape is the same), unless that one is known.
    fn learn(&mut self, key: &ShapeKey, metrics: &ShapeMetrics) {
        let fits = !metrics.ellipsized && metrics.width >= metrics.natural_width;
        let learned = Learned {
            id: metrics.id,
            natural: metrics.natural_width,
            fits,
        };
        let whole = key.unbounded();
        if fits && *key != whole && !self.shapes.contains_key(&whole) {
            self.insert_shape(whole, learned);
        }
        self.insert_shape(key.clone(), learned);
    }

    fn insert_shape(&mut self, key: ShapeKey, learned: Learned) {
        if self.shapes.insert(key.clone(), learned).is_none() {
            self.shape_order.push_back(key);
        }
        while self.shapes.len() > self.limits.shapes {
            let Some(oldest) = self.shape_order.pop_front() else {
                break;
            };
            self.shapes.remove(&oldest);
        }
    }

    /// One more reference to `key`'s GPU raster (made of `pixels`, of the run's `coverage`, if
    /// there is none), whose CPU raster the caller referenced.
    fn gpu_acquire(&mut self, key: RasterKey, pixels: Arc<TextRaster>, coverage: Arc<ShapeKey>) {
        if let Some(entry) = self.gpu.get_mut(&key) {
            if entry.refs == 0 {
                sub(&mut self.gpu_lru, entry.bytes);
                add(&mut self.gpu_in_use, entry.bytes);
            }
            entry.refs += 1;
            return;
        }
        let bytes = pixels.bytes();
        add(&mut self.gpu_in_use, bytes);
        if matches!(key.spec.paint, RasterPaint::Shadow(_)) {
            self.masks
                .entry(MaskOf {
                    coverage: Arc::clone(&coverage),
                    spec: key.spec,
                })
                .or_insert(key);
        }
        self.gpu.insert(
            key,
            GpuRaster {
                coverage,
                size: pixels.size_px(),
                pad: pixels.pad_px(),
                bytes,
                pixels: Some(pixels),
                bands: Vec::new(),
                next_row: 0,
                refs: 1,
                released: 0,
            },
        );
        self.uploads.push_back(key);
    }

    /// `holder`'s result did not fit within the referenced CPU rasters' bound: it asks for
    /// nothing until a release makes room.
    fn wait_for_room(&mut self, holder: TextHolder) {
        if let Some(holding) = self.holders.get_mut(&holder) {
            holding.waits_for_room = true;
            holding.asked = true;
        }
    }

    /// Drops one reference to `key` on both levels; room made among the referenced CPU
    /// rasters lets the holders waiting for it ask again.
    fn release(&mut self, key: RasterKey) {
        let before = self.rasters.usage().in_use.bytes;
        self.rasters.release(&key);
        if self.rasters.usage().in_use.bytes < before {
            self.holders
                .values_mut()
                .filter(|h| h.waits_for_room)
                .for_each(Holding::ask_again);
        }
        let Some(entry) = self.gpu.get_mut(&key) else {
            return;
        };
        entry.refs = entry.refs.saturating_sub(1);
        if entry.refs > 0 {
            return;
        }
        sub(&mut self.gpu_in_use, entry.bytes);
        if !entry.is_whole() {
            self.drop_gpu(&key);
            return;
        }
        self.clock += 1;
        entry.released = self.clock;
        add(&mut self.gpu_lru, entry.bytes);
        while self.gpu_lru.bytes > self.limits.gpu_lru_bytes
            || self.gpu_lru.count > self.limits.gpu_lru_count
        {
            let Some(oldest) = self
                .gpu
                .iter()
                .filter(|(_, e)| e.refs == 0)
                .min_by_key(|(_, e)| e.released)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(gone) = self.drop_gpu(&oldest) {
                sub(&mut self.gpu_lru, gone.bytes);
            }
        }
    }

    /// Drops `key`'s GPU raster, and its place among the uploads and among the masks by what
    /// they are of.
    fn drop_gpu(&mut self, key: &RasterKey) -> Option<GpuRaster<T>> {
        let gone = self.gpu.remove(key)?;
        if gone.pixels.is_some()
            && let Some(at) = self.uploads.iter().position(|queued| queued == key)
        {
            self.uploads.remove(at);
        }
        let mask = MaskOf {
            coverage: Arc::clone(&gone.coverage),
            spec: key.spec,
        };
        if self.masks.get(&mask) == Some(key) {
            self.masks.remove(&mask);
        }
        Some(gone)
    }

    /// Whether all of `key`'s raster is up in `store`'s generation.
    fn is_up<S>(&self, key: &RasterKey, store: &S) -> bool
    where
        S: UiTextureStore<Texture = T>,
    {
        (self.gpu.get(key)).is_some_and(|entry| {
            entry.is_whole() && entry.bands.iter().all(|b| store.holds(&b.texture))
        })
    }

    /// `key`'s raster if all of it is up in `store`'s generation, of the text `holder` draws.
    fn drawable<S>(&self, holder: TextHolder, key: &RasterKey, store: &S) -> Option<TextDraw<T>>
    where
        S: UiTextureStore<Texture = T>,
    {
        let entry = self.gpu.get(key).filter(|_| self.is_up(key, store))?;
        Some(TextDraw {
            key: *key,
            size: entry.size,
            pad: entry.pad,
            bands: entry
                .bands
                .iter()
                .map(|b| (b.texture.clone(), b.y, b.rows))
                .collect(),
            former: (self.holders[&holder].former.as_ref()).and_then(|f| f.under.clone()),
        })
    }

    /// Makes the GPU rasters of an earlier generation go up again from their CPU copies (the
    /// unreferenced ones are dropped); their count.
    fn renew_stale<S>(&mut self, store: &S) -> usize
    where
        S: UiTextureStore<Texture = T>,
    {
        let stale: Vec<RasterKey> = self
            .gpu
            .iter()
            .filter(|(_, e)| e.bands.iter().any(|b| !store.holds(&b.texture)))
            .map(|(k, _)| *k)
            .collect();
        let mut renewing = Vec::new();
        let mut dropped = 0;
        for key in &stale {
            let refs = self.gpu[key].refs;
            if refs == 0 {
                if let Some(gone) = self.drop_gpu(key) {
                    sub(&mut self.gpu_lru, gone.bytes);
                }
                dropped += 1;
                continue;
            }
            // The holders' references keep the CPU raster.
            let pixels = self.rasters.acquire(key);
            self.rasters.release(key);
            let entry = self.gpu.get_mut(key).expect("listed");
            entry.bands.clear();
            entry.next_row = 0;
            match pixels {
                Some(pixels) => {
                    entry.pixels = Some(pixels);
                    if !self.uploads.contains(key) {
                        self.uploads.push_back(*key);
                    }
                    renewing.push(*key);
                }
                None => {
                    // Not reached while holders reference it; asked again if it is.
                    entry.pixels = None;
                    self.holders
                        .values_mut()
                        .filter(|h| h.shown == Some(*key) || h.pending == Some(*key))
                        .for_each(Holding::ask_again);
                    dropped += 1;
                }
            }
        }
        if !stale.is_empty() {
            let renewal = self.renewal.get_or_insert_default();
            renewal.waiting.extend(renewing);
            renewal.dropped += dropped;
        }
        stale.len()
    }

    /// The worker made no mask of `width × height` px for `slot` for one raster's bounds:
    /// counted, and told once, by the window and the size alone (no text of it; m8-plan 3.1).
    fn shadow_dropped(&mut self, slot: SlotKey, width: u32, height: u32) {
        self.shadows_dropped += 1;
        if self.shadows_dropped > 1 {
            return;
        }
        let window = self.slots.get(&slot).map(|holder| holder.window);
        tracing::warn!(
            window = %window.map_or_else(|| "none".to_owned(), |w| w.to_string()),
            width,
            height,
            "a text shadow's mask is past one raster's bounds: it is not drawn (told once)"
        );
    }

    /// Counts the CPU rasters' bytes in the census, the glyphs' and the shadows' masks' apart.
    fn sync_census(&mut self) {
        let usage = self.rasters.usage();
        let shadows = usage.shadows.bytes as u64;
        let bytes = (usage.in_use.bytes + usage.lru.bytes) as u64 - shadows;
        if bytes != self.counted_bytes {
            self.counted_bytes = bytes;
            self.raster_bytes =
                (bytes > 0).then(|| self.census.track_bytes(UI_TEXT_RASTER_BYTES, bytes));
        }
        if shadows != self.counted_shadow_bytes {
            self.counted_shadow_bytes = shadows;
            self.shadow_bytes = (shadows > 0).then(|| {
                self.census
                    .track_bytes(UI_TEXT_SHADOW_RASTER_BYTES, shadows)
            });
        }
    }
}

/// The census key of the textures of `key`'s raster.
fn textures_of(key: &RasterKey) -> CensusKey {
    match key.spec.paint {
        RasterPaint::Shadow(_) => UI_TEXT_SHADOW_TEXTURES,
        RasterPaint::Color(_) => UI_TEXT_TEXTURES,
    }
}

/// The renderer's generation holds the UI's textures in its own table
/// (`vk_smithay::renderer::ui_textures`).
impl UiTextureStore for crate::vk_smithay::VkRenderer {
    type Texture = crate::vk_smithay::texture::VkTexture;
    type Error = crate::vk_smithay::VkSmithayError;

    fn upload(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        counted: Tracked,
    ) -> Result<Self::Texture, Self::Error> {
        self.upload_ui_texture(width, height, pixels, counted)
    }

    fn upload_mask(
        &mut self,
        width: u32,
        height: u32,
        coverage: &[u8],
        counted: Tracked,
    ) -> Result<Self::Texture, Self::Error> {
        self.upload_ui_mask(width, height, coverage, counted)
    }

    fn generation(&self) -> Option<std::rc::Weak<()>> {
        Some(self.ui_generation())
    }

    fn holds(&self, texture: &Self::Texture) -> bool {
        self.holds_ui_texture(texture)
    }
}

/// The text worker's owner of `window`'s requests.
pub(crate) fn slot_owner(window: WindowId) -> u64 {
    let (index, generation) = window.parts();
    (u64::from(index) << 32) | u64::from(generation)
}

fn add(usage: &mut Usage, bytes: usize) {
    usage.count += 1;
    usage.bytes += bytes;
}

fn sub(usage: &mut Usage, bytes: usize) {
    usage.count -= 1;
    usage.bytes -= bytes;
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
