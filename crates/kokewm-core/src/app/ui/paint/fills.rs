// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations' shader fills (m7-plan 4.7's UI fill ABI v1, G6; freeze table 1.5's
//! `ShaderFill` cache, CX2-13): each node a shader fills has a cache texture of its physical
//! size, of the renderer's generation, that its pieces draw as an image fill.
//!
//! | | |
//! |---|---|
//! | the key | (window, node structure id), with a slot for each output scale it shows at (J-7430: a window across two outputs of different scales keeps both pictures) |
//! | the content | the shader (its checked words), the params, the physical and logical size, the scale, the state word's version and bits, and the time (an animated fill's: seconds since the node showed on the frame clock, again from a frame of its output that left it out; else 0) |
//! | a frame paints the node | [`UiFills::shown`]: the cache's texture as it is, and a redraw asked when the content changed ([`UiFills::queue`] queues it on the renderer after the frame's pieces are made: the frame's submission draws it before what samples it, within the common budget; a queued redraw asks for a next frame while its pipeline is ready, in case the budget leaves it waiting: CXR1-1, 2026-11-15) |
//! | a fill that reads the backdrop (binding 1) | not cached: drawn again in every frame that draws the node, in the frame's order (its piece draws it: [`FillShown::live`]), into the top left of a texture with room to grow ([`room_for`]); a frame that outgrows it draws as much as it holds (the picture stretched for that frame) while a larger one is made, so that a resize never blinks it out (J-7429) |
//! | no texture yet (a first frame, a new size, a device rebuilt) | the texture is made after the frame (the node draws nothing, or its old texture stretched, until the next frame) |
//! | the budget refuses a redraw, or the pipeline is not built | the texture keeps its content (a new one is transparent) and the redraw waits for a later frame, which is asked for while its pipeline is ready, for [`ASK_WAITING`] frames in a row; then none is asked for until something that could change the budget's verdict changes: its content (a new redraw), its pipeline (not ready, then ready again: a reload), or another waiting redraw drawing (room in the budget). A frame drawn for anything else still offers it to the budget (J-7561) |
//! | the shader is not ready, or refused | nothing is drawn (the fallback: transparent) and the cache goes |
//! | the window unmaps or goes, a node no frame of its output painted for [`UNSEEN`] of them (the other outputs' frames do not count: a node on an idle output keeps its cache), the exit | the cache goes (its queued redraw taken back): a scale's slot alone when unseen, every slot otherwise |
//! | a new texture would take the caches past [`FILL_BYTES`] together | the textures of the caches painted longest ago (none an output's latest frame painted: two outputs never trade theirs) go first; if it still does not fit, or is past the cap alone, it is not made (its node draws nothing, warned once) (AU-8) |
//!
//! The commit of what a node draws changes whenever what its texture shows may (a redraw
//! asked or waiting), so that the frame that draws it composites it again.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use koke_render::{UserDrawKey, UserFillDraw};
use koke_resource::census::{Census, CensusKey, Tracked};
use koke_time::MonoTime;
use koke_ui::NodeId;

use crate::elements::ui::{UiShaderCache, UiShaderFillRun};
use crate::input::OutputId;
use crate::wm::WindowId;

/// The decorations' fill caches on the GPU.
pub(crate) const UI_FILL_TEXTURES: CensusKey = CensusKey::new("gpu.image.ui_fill");

/// The frames of its output (the one that last painted it) a cache none of them painted is
/// kept.
pub(crate) const UNSEEN: u64 = 240;

/// The frames in a row a redraw the budget leaves waiting asks for (J-7561).
pub(crate) const ASK_WAITING: u32 = 3;

/// The bytes a cache texel takes (`Rgba16Float`).
const TEXEL_BYTES: u64 = 8;

/// The most bytes the caches' textures take together, out of the renderer's offscreen pool
/// that the effects' layers and the overview lease from too (AU-8): past it the caches no
/// frame painted last go first, and a texture that still does not fit is not made.
pub(crate) const FILL_BYTES: u64 = 256 * 1024 * 1024;

fn texture_bytes(size: (u32, u32)) -> u64 {
    u64::from(size.0) * u64::from(size.1) * TEXEL_BYTES
}

/// The step a backdrop fill's texture grows by, physical px each way (J-7429).
const BACKDROP_ROOM: u32 = 64;

/// The texture a fill that reads the backdrop of `physical` px draws into: each side rounded
/// up to [`BACKDROP_ROOM`], so that a resize draws into the same texture for a while.
fn room_for(physical: (u32, u32)) -> (u32, u32) {
    let up = |v: u32| {
        v.div_ceil(BACKDROP_ROOM)
            .saturating_mul(BACKDROP_ROOM)
            .max(v)
    };
    (up(physical.0), up(physical.1))
}

/// What the renderer does for the fills: their textures, their queued redraws, and whether
/// a pipeline is built.
pub(crate) trait FillStore {
    /// Its handle of a texture.
    type Texture: Clone;

    /// Whether `texture` is of this generation.
    fn holds_fill(&self, texture: &Self::Texture) -> bool;
    /// Whether a redraw of `texture` waits for a frame.
    fn fill_pending(&self, texture: &Self::Texture) -> bool;
    /// Whether the pipeline of `key` is built (a waiting redraw can draw).
    fn fill_pipeline_ready(&self, key: &UserDrawKey) -> bool;
    /// A cache texture of `size` physical px.
    fn create_fill(&mut self, size: (u32, u32)) -> Result<Self::Texture, String>;
    /// Queues the redraw of `texture` by `draw` for the next frame.
    fn queue_fill(&mut self, texture: &Self::Texture, draw: UserFillDraw) -> Result<(), String>;
    /// Takes back a queued redraw of `texture`.
    fn cancel_fill(&mut self, texture: &Self::Texture);
}

/// What a frame paints of a node's fill.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FillWant {
    pub(crate) window: WindowId,
    pub(crate) node: NodeId,
    /// The shader's key (the declaration's).
    pub(crate) key: [u8; 32],
    /// The shader's pipeline.
    pub(crate) pipeline: UserDrawKey,
    /// Whether the shader reads binding 1 (the backdrop): not cached.
    pub(crate) backdrop: bool,
    /// Its user values (at most 16).
    pub(crate) params: Vec<f32>,
    pub(crate) animated: bool,
    /// The node's box: physical px (whole, at least 1 each) and logical px.
    pub(crate) physical: (u32, u32),
    pub(crate) logical: (f32, f32),
    /// The output's scale.
    pub(crate) scale: f32,
    /// The state word's bits (the window's atoms).
    pub(crate) state: u32,
    /// The frame's time.
    pub(crate) now: MonoTime,
    /// The frame's output.
    pub(crate) output: OutputId,
}

/// What a frame draws of a node's fill: its cache texture, the physical px of it the fill
/// covers, its commit, and the draw of a fill the frame draws now (one that reads the
/// backdrop).
#[derive(Clone, Debug)]
pub(crate) struct FillShown<T> {
    pub(crate) texture: T,
    pub(crate) size: (u32, u32),
    pub(crate) commit: u64,
    pub(crate) live: Option<UserFillDraw>,
}

/// What a texture holds, as the cache tells contents apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Content {
    shader: [u8; 32],
    params: Vec<u32>,
    physical: (u32, u32),
    logical: (u32, u32),
    scale: u32,
    state: (u32, u32),
    time: u32,
}

#[derive(Debug)]
struct Cache<T> {
    texture: T,
    size: (u32, u32),
    /// Which texture of the node it is: a new one gets a new number.
    made: u64,
    _tracked: Tracked,
}

/// What [`UiFills::queue`] is to do for a node.
#[derive(Clone, Debug)]
enum Ask {
    /// A texture of this size (a fill drawn by its frame).
    Texture((u32, u32)),
    /// A texture of the draw's size, and the redraw.
    Redraw(Content, Box<UserFillDraw>),
}

#[derive(Debug)]
struct Entry<T> {
    cache: Option<Cache<T>>,
    /// What the last redraw queued held.
    queued: Option<Content>,
    /// When a frame first painted the node (since it was last forgotten).
    since: MonoTime,
    /// The frame count when a frame last painted it.
    seen: u64,
    /// The output whose frame last painted it, and the frames of it since that left it out.
    output: OutputId,
    unseen: u64,
    ask: Option<Ask>,
    /// The frames in a row its waiting redraw asked for (J-7561).
    waited: u32,
    animated: bool,
    pipeline: UserDrawKey,
    /// The shader's key (the declaration's).
    key: [u8; 32],
}

/// What [`UiFills::queue`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FillsQueued {
    /// The redraws queued.
    pub(crate) queued: usize,
    /// The outputs are to draw again: a texture was made (its node draws from the next
    /// frame), a fill is animated, or a redraw waits while its pipeline is ready.
    pub(crate) redraw: bool,
}

/// A UI fill shader as a frame draws it: its pipeline, and whether it reads the backdrop.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FillShader {
    pub(crate) pipeline: UserDrawKey,
    pub(crate) backdrop: bool,
}

/// What an output frame paints the fills with: the renderer, the shaders the declarations
/// name (by key: a ready shader of the UI fill kind, else `None`), the frame's time and its
/// output.
pub(crate) struct FillsFrame<'f, T> {
    pub(crate) store: &'f dyn FillStore<Texture = T>,
    pub(crate) shaders: &'f dyn Fn(&[u8; 32]) -> Option<FillShader>,
    pub(crate) now: MonoTime,
    pub(crate) output: OutputId,
}

/// The fills of one window's revision as a frame paints it: the frame's, and the state word
/// of the window's atoms.
pub(crate) struct FillPaint<'p, 'f, T> {
    pub(crate) cache: &'p mut UiFills<T>,
    pub(crate) frame: &'p FillsFrame<'f, T>,
    pub(crate) state: u32,
}

impl<T: Clone> FillPaint<'_, '_, T> {
    /// What the frame draws of `run`'s fill: its cache, or nothing (its shader is not ready,
    /// or refused: the cache goes; or its texture is not up yet).
    pub(crate) fn shown(&mut self, run: &UiShaderFillRun<'_>) -> Option<UiShaderCache<T>> {
        let shader = run
            .fill
            .key
            .as_slice()
            .try_into()
            .ok()
            .and_then(|key: [u8; 32]| Some((key, (self.frame.shaders)(&key)?)));
        let Some((key, shader)) = shader else {
            self.cache.not_shown(run.window, run.node);
            return None;
        };
        let want = FillWant {
            window: run.window,
            node: run.node,
            key,
            pipeline: shader.pipeline,
            backdrop: shader.backdrop,
            params: run.fill.params.iter().take(16).copied().collect(),
            animated: run.fill.animated,
            physical: run.physical,
            logical: run.logical,
            scale: run.scale,
            state: self.state,
            now: self.frame.now,
            output: self.frame.output,
        };
        let shown = self.cache.shown(&want, self.frame.store)?;
        Some(UiShaderCache {
            texture: shown.texture,
            size: shown.size,
            commit: shown.commit,
            live: shown.live,
        })
    }
}

/// A cache's place: the window, the node, and the output scale's bits (J-7430).
type Slot = (WindowId, NodeId, u32);

/// Every node's fill cache (the module documentation); `T` is the renderer's texture handle.
pub(crate) struct UiFills<T> {
    census: Census,
    entries: HashMap<Slot, Entry<T>>,
    /// The textures of the caches that went, whose queued redraws [`UiFills::queue`] takes
    /// back.
    gone: Vec<T>,
    frames: u64,
    serial: u64,
    made: u64,
    shaders_gen: u64,
    warned: bool,
}

impl<T> std::fmt::Debug for UiFills<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiFills")
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

fn seconds(since: MonoTime, now: MonoTime) -> f32 {
    now.saturating_duration_since(since).as_secs_f32()
}

fn commit_of(value: &impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl<T: Clone> UiFills<T> {
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            census: census.clone(),
            entries: HashMap::new(),
            gone: Vec::new(),
            frames: 0,
            serial: 0,
            made: 0,
            shaders_gen: 0,
            warned: false,
        }
    }

    /// Monotonic counter bumped whenever the set of fill shader keys held changes.
    pub(crate) fn shaders_generation(&self) -> u64 {
        self.shaders_gen
    }

    /// The caches held.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The keys of the shaders the frame being painted drew (before its [`Self::queue`]),
    /// with their pipelines.
    pub(crate) fn painted_shaders(&self) -> Vec<([u8; 32], UserDrawKey)> {
        let mut keys: Vec<([u8; 32], UserDrawKey)> = self
            .entries
            .values()
            .filter(|e| e.seen == self.frames)
            .map(|e| (e.key, e.pipeline))
            .collect();
        keys.sort_unstable_by_key(|(key, _)| *key);
        keys.dedup_by_key(|(key, _)| *key);
        keys
    }

    /// The shader of `key` may not draw (its trial refused it: quarantined): every cache that
    /// draws it goes, and its fills draw the fallback.
    pub(crate) fn forget_shader(&mut self, key: [u8; 32]) {
        self.let_go_where(|_, e| e.key == key);
    }

    /// The keys of the shaders of the caches held (their pipelines are wanted).
    pub(crate) fn shaders(&self) -> Vec<[u8; 32]> {
        let mut keys: Vec<[u8; 32]> = self.entries.values().map(|e| e.key).collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    fn fresh(&mut self) -> u64 {
        self.serial += 1;
        commit_of(&("fill", self.serial))
    }

    /// What the frame draws of `want` (its texture if the node has one of `store`'s
    /// generation; `None`: nothing yet), asking for its redraw when its content changed.
    pub(crate) fn shown(
        &mut self,
        want: &FillWant,
        store: &dyn FillStore<Texture = T>,
    ) -> Option<FillShown<T>> {
        let frames = self.frames;
        let mut inserted = false;
        let entry = self
            .entries
            .entry((want.window, want.node, want.scale.to_bits()))
            .or_insert_with(|| {
                inserted = true;
                Entry {
                    cache: None,
                    queued: None,
                    since: want.now,
                    seen: frames,
                    output: want.output,
                    unseen: 0,
                    ask: None,
                    waited: 0,
                    animated: want.animated,
                    pipeline: want.pipeline,
                    key: want.key,
                }
            });
        if inserted || entry.key != want.key {
            self.shaders_gen = self.shaders_gen.wrapping_add(1);
        }
        if entry.unseen > 0 {
            // A frame of its output left it out: it shows again now.
            entry.since = want.now;
        }
        entry.seen = frames;
        entry.output = want.output;
        entry.unseen = 0;
        entry.animated = want.animated;
        entry.pipeline = want.pipeline;
        entry.key = want.key;
        let time = if want.animated {
            seconds(entry.since, want.now)
        } else {
            0.0
        };
        let mut values = [0.0; 16];
        for (slot, v) in values.iter_mut().zip(&want.params) {
            *slot = *v;
        }
        let draw = UserFillDraw {
            pipeline: want.pipeline,
            size: [
                want.physical.0 as f32,
                want.physical.1 as f32,
                want.logical.0,
                want.logical.1,
            ],
            time,
            scale: want.scale,
            state: want.state,
            values: koke_render::ops::UserValues::packed(
                &values,
                &[],
                koke_render::UserVertex::Plane,
            )
            .expect("16 values"),
        };
        let content = Content {
            shader: want.pipeline.shader,
            params: values.iter().map(|v| v.to_bits()).collect(),
            physical: want.physical,
            logical: (want.logical.0.to_bits(), want.logical.1.to_bits()),
            scale: want.scale.to_bits(),
            state: (koke_render::STATE_VERSION, want.state),
            time: time.to_bits(),
        };
        let held = entry
            .cache
            .as_ref()
            .filter(|cache| store.holds_fill(&cache.texture));
        if want.backdrop {
            let Some(cache) = held else {
                entry.ask = Some(Ask::Texture(room_for(want.physical)));
                return None;
            };
            let (texture, room) = (cache.texture.clone(), cache.size);
            let size = (want.physical.0.min(room.0), want.physical.1.min(room.1));
            let mut draw = draw;
            if size != want.physical {
                // Outgrown: as much as it holds this frame (the picture stretched), and a
                // larger one asked for.
                entry.ask = Some(Ask::Texture(room_for(want.physical)));
                draw.size[0] = size.0 as f32;
                draw.size[1] = size.1 as f32;
            }
            let commit = self.fresh();
            return Some(FillShown {
                texture,
                size,
                commit,
                live: Some(draw),
            });
        }
        let Some(cache) = held else {
            entry.ask = Some(Ask::Redraw(content, Box::new(draw)));
            return None;
        };
        let (texture, size, made) = (cache.texture.clone(), cache.size, cache.made);
        let changed = cache.size != want.physical || entry.queued.as_ref() != Some(&content);
        let waiting = store.fill_pending(&texture);
        let commit = if changed || waiting {
            if changed {
                entry.ask = Some(Ask::Redraw(content, Box::new(draw)));
            }
            self.fresh()
        } else {
            commit_of(&(&content, made))
        };
        Some(FillShown {
            texture,
            size,
            commit,
            live: None,
        })
    }

    /// How many caches have a redraw queued on `store` that no submission drew yet (GPU
    /// tests: the redraws the budget spread are all drawn once the outputs settle, CXR1-2).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn pending_count(&self, store: &dyn FillStore<Texture = T>) -> usize {
        (self.entries.values())
            .filter_map(|entry| entry.cache.as_ref())
            .filter(|cache| store.fill_pending(&cache.texture))
            .count()
    }

    /// The node's fill draws nothing (its shader is not ready, or refused): its caches go.
    pub(crate) fn not_shown(&mut self, window: WindowId, node: NodeId) {
        self.let_go_where(|(w, n, _), _| *w == window && *n == node);
    }

    /// Every cache whose slot and entry `gone` holds goes.
    fn let_go_where(&mut self, gone: impl Fn(&Slot, &Entry<T>) -> bool) {
        let slots: Vec<Slot> = self
            .entries
            .iter()
            .filter(|(slot, entry)| gone(slot, entry))
            .map(|(slot, _)| *slot)
            .collect();
        if !slots.is_empty() {
            self.shaders_gen = self.shaders_gen.wrapping_add(1);
        }
        for slot in slots {
            if let Some(entry) = self.entries.remove(&slot) {
                self.let_go(entry);
            }
        }
    }

    fn let_go(&mut self, entry: Entry<T>) {
        if let Some(cache) = entry.cache {
            self.gone.push(cache.texture);
        }
    }

    /// After `output`'s frame's pieces were made: the textures asked for are made and the
    /// redraws asked for queued on `store`; the caches no frame of their output painted for
    /// [`UNSEEN`] of them go.
    pub(crate) fn queue(
        &mut self,
        output: OutputId,
        store: &mut dyn FillStore<Texture = T>,
    ) -> FillsQueued {
        let mut done = FillsQueued::default();
        let frames = self.frames;
        for entry in self.entries.values_mut() {
            if entry.output == output && entry.seen != frames {
                entry.unseen += 1;
            }
        }
        self.let_go_where(|_, e| e.unseen >= UNSEEN);
        for texture in self.gone.drain(..) {
            store.cancel_fill(&texture);
        }
        // A waiting redraw that drew (or went) made room in the budget: the others ask again.
        let drained = self.entries.values().any(|e| {
            e.waited > 0
                && !e
                    .cache
                    .as_ref()
                    .is_some_and(|c| store.fill_pending(&c.texture))
        });
        if drained {
            for entry in self.entries.values_mut() {
                entry.waited = 0;
            }
        }
        let mut failed = None;
        let slots: Vec<Slot> = self.entries.keys().copied().collect();
        for slot in slots {
            let Some(entry) = self.entries.get_mut(&slot) else {
                continue;
            };
            let painted = entry.seen == frames;
            done.redraw |= painted && entry.animated;
            let Some(ask) = entry.ask.take() else {
                let waits = entry
                    .cache
                    .as_ref()
                    .is_some_and(|c| store.fill_pending(&c.texture));
                if waits && store.fill_pipeline_ready(&entry.pipeline) {
                    entry.waited = entry.waited.saturating_add(1);
                    done.redraw |= entry.waited <= ASK_WAITING;
                } else {
                    entry.waited = 0;
                }
                continue;
            };
            entry.waited = 0;
            let size = match &ask {
                Ask::Texture(size) => *size,
                Ask::Redraw(content, _) => content.physical,
            };
            let usable = entry
                .cache
                .as_ref()
                .is_some_and(|c| c.size == size && store.holds_fill(&c.texture));
            if !usable {
                if !self.make_room(slot, texture_bytes(size), store) {
                    failed = Some(format!(
                        "the decorations' shader fill caches are at their cap of {} MiB",
                        FILL_BYTES >> 20
                    ));
                    continue;
                }
                let entry = self.entries.get_mut(&slot).expect("its slot is kept");
                match store.create_fill(size) {
                    Ok(texture) => {
                        if let Some(old) = entry.cache.take() {
                            store.cancel_fill(&old.texture);
                        }
                        self.made += 1;
                        entry.cache = Some(Cache {
                            texture,
                            size,
                            made: self.made,
                            _tracked: self
                                .census
                                .track_bytes(UI_FILL_TEXTURES, texture_bytes(size)),
                        });
                        entry.queued = None;
                        done.redraw = true;
                    }
                    Err(e) => {
                        failed = Some(e);
                        continue;
                    }
                }
            }
            let Some(entry) = self.entries.get_mut(&slot) else {
                continue;
            };
            if let (Ask::Redraw(content, draw), Some(cache)) = (ask, &entry.cache) {
                match store.queue_fill(&cache.texture, *draw) {
                    Ok(()) => {
                        entry.queued = Some(content);
                        done.queued += 1;
                        // The frame's submission may leave it waiting (the budget): a next
                        // frame offers it again (CXR1-1).
                        done.redraw |= store.fill_pipeline_ready(&entry.pipeline);
                    }
                    Err(e) => failed = Some(e),
                }
            }
        }
        // Told once until a frame queues again (a lost device fails every frame until the
        // rebuild).
        match failed {
            Some(e) if !std::mem::replace(&mut self.warned, true) => {
                tracing::warn!("a decoration's shader fill cannot be drawn now: {e}");
            }
            Some(_) => {}
            None if done.queued > 0 => self.warned = false,
            None => {}
        }
        self.frames += 1;
        done
    }

    /// Whether a texture of `bytes` for `slot` fits [`FILL_BYTES`] with the other caches'
    /// (the slot's own is replaced), once the caches painted longest ago that their outputs'
    /// latest frames left out let go of their textures as needed. A cache an output's latest
    /// frame painted keeps its texture, so that two outputs never trade theirs at every frame;
    /// one past the cap alone lets go of nothing.
    fn make_room(
        &mut self,
        slot: Slot,
        bytes: u64,
        store: &mut dyn FillStore<Texture = T>,
    ) -> bool {
        if bytes > FILL_BYTES {
            return false;
        }
        loop {
            let others: u64 = self
                .entries
                .iter()
                .filter(|(s, _)| **s != slot)
                .filter_map(|(_, e)| e.cache.as_ref())
                .map(|cache| texture_bytes(cache.size))
                .sum();
            if others.saturating_add(bytes) <= FILL_BYTES {
                return true;
            }
            let oldest = self
                .entries
                .iter()
                .filter(|(s, e)| **s != slot && e.cache.is_some() && e.unseen > 0)
                .min_by_key(|(_, e)| e.seen)
                .map(|(s, _)| *s);
            let Some(oldest) = oldest.and_then(|s| self.entries.get_mut(&s)) else {
                return false;
            };
            oldest.queued = None;
            if let Some(cache) = oldest.cache.take() {
                store.cancel_fill(&cache.texture);
            }
        }
    }

    /// Window `window` unmapped or went: its caches go.
    pub(crate) fn forget_window(&mut self, window: WindowId) {
        self.let_go_where(|(w, _, _), _| *w == window);
    }

    /// Every cache goes without the renderer (the exit, or a lost device's rebuild: the
    /// textures are of its old generation, and their queued redraws went with it).
    pub(crate) fn let_go_of_textures(&mut self) {
        if !self.entries.is_empty() {
            self.shaders_gen = self.shaders_gen.wrapping_add(1);
        }
        self.entries.clear();
        self.gone.clear();
    }
}

#[cfg(test)]
mod tests;
