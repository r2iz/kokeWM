// SPDX-License-Identifier: GPL-3.0-or-later
//! The text worker (ADR-031 decision 18; m6-plan 3 の 26, 4.11): one thread owns a
//! [`Typesetter`] (loading the fonts, shaping, rasterizing); the main loop asks and takes the
//! results within a budget, never shaping itself.
//!
//! - Requests are reserved when made (count and bytes) and held until their result is taken
//!   or dropped. The latest request of a slot replaces an older one still waiting, in its
//!   place in the queue; past the bound the oldest waiting request is dropped (reported in
//!   [`Polled::dropped`]: ask again later).
//! - Before it rasterizes, the worker reserves the raster's bytes in the result queue; with
//!   no room it waits (backpressure). A result alone always passes.
//! - A result is current when it answers its slot's latest request under fonts no older
//!   than the newest asked for; others are dropped, never taken.
//! - [`TextWorker::poll`] takes up to its budget (at least one result), turning by owner so
//!   that no owner takes two while another waits.
//! - The text shadows' work area a mask left (J-8466: at most 1 MiB kept between masks) is
//!   let go of once the worker waited [`WorkerLimits::shadow_work_idle`] with no request.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::fonts::{FontEpoch, FontLibrary};
use crate::measures::{LearnedMeasures, MeasureDiff};
use crate::raster::{self, RasterError, RasterKey, RasterSpec, TextRaster};
use crate::shape::{ShapeKey, ShapeMetrics, Typesetter, TypesetterLimits};
use crate::style::TextStyle;

/// What a request is for: a run of an owner (such as a window's title run). The latest
/// request of a slot replaces the older ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotKey {
    /// The owner (a window, say): [`TextWorker::cancel_owner`] cancels all its runs, and
    /// [`TextWorker::poll`] turns by owner.
    pub owner: u64,
    /// The run of the owner.
    pub run: u32,
}

/// A request's number: increasing, unique for the worker's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(u64);

/// A run to set, and how to rasterize it if it is to be.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRequest {
    /// The text.
    pub text: String,
    /// Its style.
    pub style: TextStyle,
    /// Its room in logical px (infinite: none).
    pub max_width: f32,
    /// The raster wanted, if any (none: the shape's metrics only, for a layout).
    pub raster: Option<RasterSpec>,
}

/// A request's answer.
#[derive(Debug)]
pub struct TextResult {
    /// Its slot.
    pub slot: SlotKey,
    /// The request it answers.
    pub request: RequestId,
    /// The shape's key (with the font epoch it was set under).
    pub key: ShapeKey,
    /// The shape's metrics.
    pub metrics: ShapeMetrics,
    /// The raster asked for, and its key.
    pub raster: Option<(RasterKey, TextRaster)>,
    /// Why the raster asked for is not in it: [`RasterError::PastBounds`], a shadow's mask
    /// past one raster's bounds (none is made of that spec: do not ask again for it), or
    /// [`RasterError::NoShape`], its shape gone from the cache meanwhile.
    pub not_made: Option<RasterError>,
}

/// The fonts were loaded: what came before this epoch no longer matches (ask again for the
/// runs drawn).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontsLoaded {
    /// The new epoch.
    pub epoch: FontEpoch,
    /// The faces loaded.
    pub faces: usize,
}

/// What one [`TextWorker::poll`] took.
#[derive(Debug, Default)]
pub struct Polled {
    /// The current results, within the take budget.
    pub results: Vec<TextResult>,
    /// The fonts were loaded since the last poll.
    pub fonts: Option<FontsLoaded>,
    /// The slots whose requests were dropped for the request queue's bound.
    pub dropped: Vec<SlotKey>,
}

/// A bound of a count and bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    /// The count.
    pub count: usize,
    /// The bytes.
    pub bytes: usize,
}

/// A count and bytes in use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// The count.
    pub count: usize,
    /// The bytes.
    pub bytes: usize,
}

/// The worker's bounds (m6-plan 4.11; values inferred, the take's 1 MiB from M6 P0 8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerLimits {
    /// Requests made and not yet taken or dropped (their text's bytes).
    pub requests: Bound,
    /// Results waiting to be taken (their rasters' bytes, reserved before rastering).
    pub results: Bound,
    /// One poll's take (results and their rasters' bytes; at least one result).
    pub take: Bound,
    /// The typesetter's caches.
    pub typesetter: TypesetterLimits,
    /// How long the worker waits with no request before it lets go of the text shadows' work
    /// area kept between masks (J-8466's keep: [`Accounts::shadow_work`]).
    pub shadow_work_idle: Duration,
}

/// [`WorkerLimits::shadow_work_idle`]'s default (as the client textures' idle limit).
const SHADOW_WORK_IDLE: Duration = Duration::from_secs(10);

impl Default for WorkerLimits {
    fn default() -> Self {
        Self {
            requests: Bound {
                count: 256,
                bytes: 8 << 20,
            },
            results: Bound {
                count: 64,
                bytes: 16 << 20,
            },
            take: Bound {
                count: 16,
                bytes: 1 << 20,
            },
            typesetter: TypesetterLimits::default(),
            shadow_work_idle: SHADOW_WORK_IDLE,
        }
    }
}

/// The worker's accounts (ADR-031 decision 18): requests, the one in flight (its raster's
/// reserved bytes), results waiting, shapes, font files read, the shadows' work area and the
/// shadows' masks not made. The CPU rasters held are the [`RasterCache`](crate::RasterCache)'s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accounts {
    /// Requests made and not yet taken or dropped.
    pub requests: Usage,
    /// The request the worker is on, with its raster's bytes reserved in the result queue.
    pub in_flight: Usage,
    /// Results waiting to be taken (the one in flight is not among them).
    pub results: Usage,
    /// Shapes cached.
    pub shapes: Usage,
    /// Font files read (a collection's faces are one file) and their mapped bytes.
    pub fonts: Usage,
    /// The text shadows' work area kept between masks (one while it holds any bytes; J-8466:
    /// at most 1 MiB, let go of once the worker waited [`WorkerLimits::shadow_work_idle`]
    /// with no request), apart from the masks' rasters.
    pub shadow_work: Usage,
    /// The text shadows' masks not made for one raster's bounds, since the worker started
    /// ([`RasterError::PastBounds`]).
    pub shadows_dropped: u64,
}

/// A run's measure for a layout, in logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    /// The box's width.
    pub width: f32,
    /// The line's height.
    pub height: f32,
    /// The baseline below the top.
    pub baseline: f32,
    /// Whether it is the shape's own (else an estimate until the shape comes: the run's
    /// natural width within the room, or no width before any shape of it).
    pub exact: bool,
}

/// Why the worker could not start.
#[derive(Debug, thiserror::Error)]
pub enum TextError {
    /// The thread did not start.
    #[error("cannot start the text worker's thread: {0}")]
    Spawn(#[source] std::io::Error),
}

/// The main loop's handle on the text worker: requests, cancels, takes results, measures.
/// Never blocks on the worker's work. Dropping it stops the worker (and waits for the run
/// at hand).
pub struct TextWorker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    limits: WorkerLimits,
    next_request: u64,
    /// The epoch asked for: results of older fonts are dropped.
    wanted: FontEpoch,
    /// The owner the last poll took from.
    turn: Option<u64>,
    /// What the polls learned, read in the newest epoch loaded that a poll has seen.
    measures: LearnedMeasures,
    /// What the last poll learned.
    learned: MeasureDiff,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Waiting>,
    latest: HashMap<SlotKey, RequestId>,
    requests: Usage,
    in_flight: Usage,
    results: VecDeque<Done>,
    result_usage: Usage,
    shapes: Usage,
    fonts: Usage,
    shadow_work: Usage,
    shadows_dropped: u64,
    loaded: Option<FontsLoaded>,
    reloads_asked: u64,
    /// The library the next reload loads in place of the worker's ([`TextWorker::load_fonts`]).
    library: Option<FontLibrary>,
    dropped: Vec<SlotKey>,
    stop: bool,
}

struct Waiting {
    slot: SlotKey,
    id: RequestId,
    request: TextRequest,
    bytes: usize,
}

struct Done {
    result: TextResult,
    request_bytes: usize,
    raster_bytes: usize,
}

impl State {
    fn is_latest(&self, slot: SlotKey, id: RequestId) -> bool {
        self.latest.get(&slot) == Some(&id)
    }

    fn release_request(&mut self, bytes: usize) {
        self.requests.count -= 1;
        self.requests.bytes -= bytes;
    }

    fn release_result(&mut self, done: &Done) {
        self.release_request(done.request_bytes);
        self.result_usage.count -= 1;
        self.result_usage.bytes -= done.raster_bytes;
    }

    /// Drops the waiting requests and results that `drop` says.
    fn drop_where(&mut self, drop: impl Fn(SlotKey) -> bool) {
        let (gone, kept): (Vec<_>, Vec<_>) = self.queue.drain(..).partition(|w| drop(w.slot));
        self.queue = kept.into();
        gone.iter().for_each(|w| self.release_request(w.bytes));
        let (gone, kept): (Vec<_>, Vec<_>) =
            self.results.drain(..).partition(|d| drop(d.result.slot));
        self.results = kept.into();
        gone.iter().for_each(|d| self.release_result(d));
    }
}

/// What the worker calls, on its own thread, once it put something for [`TextWorker::poll`]
/// to take (the fonts loaded, a result) or let go of its idle shadows' work area (for
/// [`TextWorker::accounts`]' readers): a main loop's wake, say. It must not block.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

impl TextWorker {
    /// Starts the worker: it loads `library`'s fonts on its own thread (this returns at
    /// once; requests wait meanwhile, and a [`Polled::fonts`] tells when they are loaded).
    pub fn spawn(library: FontLibrary, limits: WorkerLimits) -> Result<Self, TextError> {
        Self::spawn_waking(library, limits, Arc::new(|| {}))
    }

    /// [`Self::spawn`], the worker calling `wake` whenever a poll has something new to take.
    pub fn spawn_waking(
        library: FontLibrary,
        limits: WorkerLimits,
        wake: Wake,
    ) -> Result<Self, TextError> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
        });
        let worker = shared.clone();
        let thread = std::thread::Builder::new()
            .name("koke-text".into())
            .spawn(move || run(&worker, &library, limits, &*wake))
            .map_err(TextError::Spawn)?;
        Ok(Self {
            shared,
            thread: Some(thread),
            limits,
            next_request: 0,
            wanted: FontEpoch::NONE.next(),
            turn: None,
            measures: LearnedMeasures::default(),
            learned: MeasureDiff::default(),
        })
    }

    /// Asks for `request` as `slot`'s latest: it replaces the slot's older request still
    /// waiting, and the slot's older results are dropped. A raster's subpixel offset is
    /// taken modulo 4 here, so that the result's [`RasterKey`] is the one of 0..=3.
    pub fn request(&mut self, slot: SlotKey, mut request: TextRequest) -> RequestId {
        if let Some(spec) = &mut request.raster {
            spec.subpixel_x %= 4;
        }
        let id = RequestId(self.next_request);
        self.next_request += 1;
        let bytes = request.text.len() + REQUEST_BYTES;
        let bound = self.limits.requests;
        let mut state = lock(&self.shared);
        state.latest.insert(slot, id);
        let (gone, kept): (Vec<_>, Vec<_>) =
            state.results.drain(..).partition(|d| d.result.slot == slot);
        state.results = kept.into();
        gone.iter().for_each(|d| state.release_result(d));
        if let Some(waiting) = state.queue.iter_mut().find(|w| w.slot == slot) {
            let old = std::mem::replace(&mut waiting.bytes, bytes);
            waiting.id = id;
            waiting.request = request;
            state.requests.bytes = state.requests.bytes - old + bytes;
        } else {
            state.queue.push_back(Waiting {
                slot,
                id,
                request,
                bytes,
            });
            state.requests.count += 1;
            state.requests.bytes += bytes;
        }
        while state.requests.count > bound.count || state.requests.bytes > bound.bytes {
            // The oldest waiting request but this one, which may be at the front, replaced
            // in its place (J-3687; CP-M6-2's D2-04).
            let Some(at) = state.queue.iter().position(|w| w.id != id) else {
                break;
            };
            let Some(oldest) = state.queue.remove(at) else {
                break;
            };
            state.release_request(oldest.bytes);
            state.latest.remove(&oldest.slot);
            state.dropped.push(oldest.slot);
        }
        drop(state);
        self.shared.wake.notify_all();
        id
    }

    /// Cancels `slot`: its waiting request and results are dropped, and a result in
    /// flight will be.
    pub fn cancel(&mut self, slot: SlotKey) {
        let mut state = lock(&self.shared);
        state.latest.remove(&slot);
        state.drop_where(|s| s == slot);
        drop(state);
        self.shared.wake.notify_all();
    }

    /// Cancels every slot of `owner` (a window unmapped).
    pub fn cancel_owner(&mut self, owner: u64) {
        let mut state = lock(&self.shared);
        state.latest.retain(|slot, _| slot.owner != owner);
        state.drop_where(|s| s.owner == owner);
        drop(state);
        self.shared.wake.notify_all();
    }

    /// Asks the worker to load the fonts again (a new epoch, before its next request): the
    /// results of the older fonts are dropped from now on.
    pub fn reload_fonts(&mut self) {
        self.wanted = self.wanted.next();
        lock(&self.shared).reloads_asked += 1;
        self.shared.wake.notify_all();
    }

    /// Asks the worker to load `library`'s fonts in place of its own (other directories or
    /// families): as [`Self::reload_fonts`], a new epoch whose fonts are `library`'s from
    /// then on.
    pub fn load_fonts(&mut self, library: FontLibrary) {
        lock(&self.shared).library = Some(library);
        self.reload_fonts();
    }

    /// Takes the current results within the take budget (at least one), turning by owner;
    /// never blocks on the worker's work.
    pub fn poll(&mut self) -> Polled {
        let mut state = lock(&self.shared);
        let fonts = state.loaded.take();
        let epoch = fonts.as_ref().map_or(self.measures.epoch(), |loaded| {
            self.measures.epoch().max(loaded.epoch)
        });
        let dropped = std::mem::take(&mut state.dropped);
        let wanted = self.wanted;
        let st = &mut *state;
        let (stale, current): (Vec<_>, Vec<_>) = st.results.drain(..).partition(|d| {
            d.result.key.epoch() < wanted
                || st.latest.get(&d.result.slot) != Some(&d.result.request)
        });
        st.results = current.into();
        stale.iter().for_each(|d| st.release_result(d));

        let budget = self.limits.take;
        let (mut results, mut bytes) = (Vec::new(), 0usize);
        while let Some(at) = next_turn(&state.results, self.turn) {
            let raster_bytes = state.results[at].raster_bytes;
            if !results.is_empty()
                && (results.len() >= budget.count || bytes + raster_bytes > budget.bytes)
            {
                break;
            }
            let Some(done) = state.results.remove(at) else {
                break;
            };
            state.release_result(&done);
            state.latest.remove(&done.result.slot);
            bytes += raster_bytes;
            self.turn = Some(done.result.slot.owner);
            results.push(done.result);
        }
        drop(state);
        self.shared.wake.notify_all();
        self.learned = self.measures.learn(
            epoch,
            results.iter().map(|result| (&result.key, &result.metrics)),
        );
        Polled {
            results,
            fonts,
            dropped,
        }
    }

    /// The accounts.
    pub fn accounts(&self) -> Accounts {
        let state = lock(&self.shared);
        Accounts {
            requests: state.requests,
            in_flight: state.in_flight,
            results: state.result_usage,
            shapes: state.shapes,
            fonts: state.fonts,
            shadow_work: state.shadow_work,
            shadows_dropped: state.shadows_dropped,
        }
    }

    /// The newest font epoch a poll has seen ([`FontEpoch::NONE`] before the first).
    pub fn font_epoch(&self) -> FontEpoch {
        self.measures.epoch()
    }

    /// Measures `text` in `style` within `room` for a layout, from the shapes taken so far
    /// (ADR-031's `TextMeasure`; m6-plan 3 の 26): the shape's own metrics when one of this
    /// key came, else the run's natural width within the room (`exact: false`), else no
    /// width and the line's height. A layout measured inexactly is laid out again when the
    /// shape comes.
    pub fn measure(&self, text: &str, style: &TextStyle, room: f32) -> Measure {
        self.measures.measure(text, style, room)
    }

    /// What [`Self::measure`] answers from: the measures the polls learned (for a copy
    /// elsewhere to start from).
    pub fn learned_measures(&self) -> &LearnedMeasures {
        &self.measures
    }

    /// What the last poll learned (empty before the first): applied to a copy that held what
    /// [`Self::learned_measures`] held before that poll, in the order of the polls, it makes
    /// the copy measure as [`Self::measure`] does.
    pub fn last_learned(&self) -> &MeasureDiff {
        &self.learned
    }

    /// Whether the worker's thread still runs (a panic ends it; its results stop coming).
    pub fn is_alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for TextWorker {
    fn drop(&mut self) {
        lock(&self.shared).stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The shared state, locked. A panic of the worker's thread poisons nothing it leaves half
/// done: the state is changed only in whole steps.
fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The index of the next result to take: the first of the next owner after `turn` (in the
/// owners' order, cyclically).
fn next_turn(results: &VecDeque<Done>, turn: Option<u64>) -> Option<usize> {
    let owner_of = |i: usize| results[i].result.slot.owner;
    let after = (0..results.len())
        .filter(|&i| turn.is_none_or(|t| owner_of(i) > t))
        .min_by_key(|&i| (owner_of(i), i));
    after.or_else(|| (0..results.len()).min_by_key(|&i| (owner_of(i), i)))
}

/// The accounts' line of `typesetter`'s shadows' work area: one while it holds any bytes.
fn shadow_work(typesetter: &Typesetter) -> Usage {
    let bytes = typesetter.shadow_work_bytes();
    Usage {
        count: usize::from(bytes > 0),
        bytes,
    }
}

/// A request's bytes besides its text (an estimate for the account).
const REQUEST_BYTES: usize = std::mem::size_of::<TextRequest>() + 64;

/// The worker's thread: loads the fonts, then serves the requests in their order, loading
/// the fonts again when asked; `wake` once fonts or a result wait for a poll (outside the
/// lock).
fn run(
    shared: &Shared,
    library: &FontLibrary,
    limits: WorkerLimits,
    wake: &(dyn Fn() + Send + Sync),
) {
    let mut library = library.clone();
    let mut typesetter = Typesetter::load(&library, limits.typesetter);
    let mut reloads = 0;
    let publish = |typesetter: &Typesetter, state: &mut State| {
        let loaded = FontsLoaded {
            epoch: typesetter.epoch(),
            faces: typesetter.faces(),
        };
        tracing::info!(
            faces = loaded.faces,
            epoch = loaded.epoch.get(),
            "fonts loaded"
        );
        if loaded.faces == 0 {
            tracing::warn!("no fonts were found: decorations draw no text");
        }
        state.loaded = Some(loaded);
        (state.shapes, state.fonts) = typesetter.usage();
    };
    publish(&typesetter, &mut lock(shared));
    wake();
    loop {
        let mut state = lock(shared);
        let waiting = loop {
            if state.stop {
                return;
            }
            if state.reloads_asked > reloads {
                break None;
            }
            if let Some(waiting) = state.queue.pop_front() {
                break Some(waiting);
            }
            if state.shadow_work.bytes > 0 {
                let idle = |state: &mut State| {
                    !state.stop && state.reloads_asked <= reloads && state.queue.is_empty()
                };
                let (waited, timeout) = shared
                    .wake
                    .wait_timeout_while(state, limits.shadow_work_idle, idle)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state = waited;
                if timeout.timed_out() {
                    typesetter.let_go_of_shadow_work();
                    state.shadow_work = shadow_work(&typesetter);
                    drop(state);
                    wake();
                    state = lock(shared);
                }
                continue;
            }
            state = shared
                .wake
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        };
        let Some(Waiting {
            slot,
            id,
            request,
            bytes,
        }) = waiting
        else {
            if let Some(next) = state.library.take() {
                library = next;
            }
            drop(state);
            typesetter.reload(&library);
            reloads += 1;
            publish(&typesetter, &mut lock(shared));
            wake();
            continue;
        };
        state.in_flight = Usage { count: 1, bytes: 0 };
        drop(state);

        #[cfg(test)]
        if let Some(gate) = &library.shape_gate {
            gate.pass();
        }
        let metrics = typesetter.shape(&request.text, &request.style, request.max_width);
        let key = ShapeKey::new(
            &request.text,
            &request.style,
            request.max_width,
            typesetter.epoch(),
        );
        let reserve = request
            .raster
            .map_or(0, |spec| raster::reserved_bytes(&metrics, spec));

        let mut state = lock(shared);
        state.in_flight.bytes = reserve;
        let result_bound = limits.results;
        loop {
            let full = state.result_usage.count >= result_bound.count
                || state.result_usage.bytes + reserve > result_bound.bytes;
            if state.stop || !state.is_latest(slot, id) || !full || state.results.is_empty() {
                break;
            }
            state = shared
                .wake
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if state.stop {
            return;
        }
        if !state.is_latest(slot, id) {
            state.in_flight = Usage::default();
            state.release_request(bytes);
            continue;
        }
        drop(state);

        let made = request
            .raster
            .map(|spec| typesetter.raster(metrics.id, spec).map(|r| (spec, r)));
        let (raster, not_made) = match made {
            None => (None, None),
            Some(Ok((spec, raster))) => (
                Some((
                    RasterKey {
                        shape: metrics.id,
                        spec,
                    },
                    raster,
                )),
                None,
            ),
            Some(Err(error)) => (None, Some(error)),
        };
        let raster_bytes = raster.as_ref().map_or(0, |(_, r)| r.bytes());

        let mut state = lock(shared);
        state.in_flight = Usage::default();
        (state.shapes, state.fonts) = typesetter.usage();
        state.shadow_work = shadow_work(&typesetter);
        if matches!(not_made, Some(RasterError::PastBounds { .. })) {
            state.shadows_dropped += 1;
        }
        let done = Done {
            result: TextResult {
                slot,
                request: id,
                key,
                metrics,
                raster,
                not_made,
            },
            request_bytes: bytes,
            raster_bytes,
        };
        let queued = state.is_latest(slot, id);
        if queued {
            state.result_usage.count += 1;
            state.result_usage.bytes += raster_bytes;
            state.results.push_back(done);
        } else {
            state.release_request(bytes);
        }
        drop(state);
        shared.wake.notify_all();
        if queued {
            wake();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! L0 (m6-plan 6.1, U3): the worker's queue table: start-up off the caller's thread, the
    //! latest of a slot replaces the older ones, the bounds of the request and result queues
    //! (the results' bytes reserved before the raster: backpressure), the stale and
    //! cancelled results dropped, the take budget turning by owner, the font epoch, and the
    //! measuring from what came back.

    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use koke_geom::Scale120;

    use super::*;
    use crate::fonts::Families;
    use crate::measures::MEASURES;
    use crate::raster::RasterPaint;
    use crate::style::{FontFamily, Overflow};

    /// Holds the font loading of a test's library, or the worker's shaping, until it is
    /// opened.
    #[derive(Debug, Default)]
    pub(crate) struct Gate {
        open: std::sync::Mutex<bool>,
        opened: std::sync::Condvar,
        reached: std::sync::atomic::AtomicBool,
    }

    impl Gate {
        pub(crate) fn pass(&self) {
            self.reached
                .store(true, std::sync::atomic::Ordering::SeqCst);
            let mut open = self.open.lock().unwrap();
            while !*open {
                open = self.opened.wait(open).unwrap();
            }
        }

        pub(crate) fn open(&self) {
            *self.open.lock().unwrap() = true;
            self.opened.notify_all();
        }

        /// Whether something came to the gate.
        fn reached(&self) -> bool {
            self.reached.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    fn library() -> FontLibrary {
        FontLibrary::from_dirs(
            [Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts")],
            "ja-JP",
        )
    }

    /// A worker whose font loading waits for the returned gate.
    fn gated(limits: WorkerLimits) -> (TextWorker, Arc<Gate>) {
        let gate = Arc::new(Gate::default());
        let mut library = library();
        library.gate = Some(gate.clone());
        (TextWorker::spawn(library, limits).expect("a worker"), gate)
    }

    fn style() -> TextStyle {
        TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Ellipsis)
    }

    fn shape_only(text: &str) -> TextRequest {
        TextRequest {
            text: text.to_owned(),
            style: style(),
            max_width: 400.0,
            raster: None,
        }
    }

    fn with_raster(text: &str) -> TextRequest {
        TextRequest {
            raster: Some(RasterSpec {
                scale: Scale120::from_wire(180).unwrap(),
                paint: RasterPaint::Color([255; 4]),
                subpixel_x: 0,
            }),
            ..shape_only(text)
        }
    }

    fn slot(owner: u64, run: u32) -> SlotKey {
        SlotKey { owner, run }
    }

    /// Waits (up to 10 s) until `done` holds of the worker's accounts.
    fn wait_for(worker: &TextWorker, done: impl Fn(&Accounts) -> bool) {
        for _ in 0..10_000 {
            if done(&worker.accounts()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("timed out: {:?}", worker.accounts());
    }

    /// Polls until `count` results came (up to 10 s), keeping the font events.
    fn take(worker: &mut TextWorker, count: usize) -> (Vec<TextResult>, Vec<FontsLoaded>) {
        let (mut results, mut fonts) = (Vec::new(), Vec::new());
        for _ in 0..10_000 {
            let polled = worker.poll();
            results.extend(polled.results);
            fonts.extend(polled.fonts);
            if results.len() >= count {
                return (results, fonts);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("timed out with {} results", results.len());
    }

    #[test]
    fn the_worker_starts_without_blocking_the_caller() {
        let (mut worker, gate) = gated(WorkerLimits::default());
        assert!(worker.is_alive());
        assert_eq!(worker.font_epoch(), FontEpoch::NONE);
        worker.request(slot(1, 0), with_raster("kokeWM"));
        assert!(
            worker.poll().results.is_empty(),
            "the fonts are not loaded yet"
        );
        assert_eq!(worker.accounts().requests.count, 1);
        gate.open();
        let (results, fonts) = take(&mut worker, 1);
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].faces, 5, "the five bundled faces");
        assert!(fonts[0].epoch > FontEpoch::NONE);
        assert_eq!(worker.font_epoch(), fonts[0].epoch);
        assert_eq!(results[0].key.epoch(), fonts[0].epoch);
        let (key, raster) = results[0].raster.as_ref().expect("a raster");
        assert_eq!(key.shape, results[0].metrics.id);
        assert_eq!(
            raster.size_px().1,
            (results[0].metrics.height * 1.5).ceil() as u32
        );
    }

    /// m8-plan 3.1: a text shadow's mask comes as a raster of its key (the shape, the scale,
    /// the subpixel offset, the radius and the spread), its room around the box; one past one
    /// raster's bounds comes as not made, counted, while the run's glyphs of the same request
    /// still come (asked apart). The work area kept between masks shows in the accounts,
    /// within 1 MiB.
    #[test]
    fn a_shadow_s_mask_comes_and_one_past_the_bounds_is_counted() {
        let (mut worker, gate) = gated(WorkerLimits::default());
        gate.open();
        let shadow = |text: &str, max_width: f32, radius: f32| TextRequest {
            max_width,
            raster: Some(RasterSpec {
                scale: Scale120::from_wire(240).unwrap(),
                paint: RasterPaint::Shadow(crate::ShadowSpec::new(radius, 2.0)),
                subpixel_x: 0,
            }),
            ..shape_only(text)
        };
        worker.request(slot(1, 0), shadow("kokeWM", 400.0, 8.0));
        let (results, _) = take(&mut worker, 1);
        let (key, mask) = results[0].raster.as_ref().expect("a mask");
        assert_eq!(results[0].not_made, None);
        assert_eq!(
            key.spec.paint,
            RasterPaint::Shadow(crate::ShadowSpec::new(8.0, 2.0))
        );
        assert_eq!(mask.pad_px(), 21);
        assert_eq!(
            mask.size_px().1,
            (results[0].metrics.height * 2.0).ceil() as u32 + 42
        );
        let accounts = worker.accounts();
        assert_eq!(accounts.shadows_dropped, 0);
        assert_eq!(accounts.shadow_work.count, 1);
        assert!(
            accounts.shadow_work.bytes > 0 && accounts.shadow_work.bytes <= 1 << 20,
            "{accounts:?}"
        );

        let long = "kokeWM ".repeat(80);
        worker.request(slot(2, 0), shadow(&long, 4096.0, 64.0));
        let mut glyphs = with_raster(&long);
        glyphs.max_width = 4096.0;
        glyphs.raster = Some(RasterSpec {
            scale: Scale120::from_wire(240).unwrap(),
            ..glyphs.raster.unwrap()
        });
        worker.request(slot(2, 1), glyphs);
        let (results, _) = take(&mut worker, 2);
        let dropped = results.iter().find(|r| r.slot == slot(2, 0)).unwrap();
        let text = results.iter().find(|r| r.slot == slot(2, 1)).unwrap();
        assert!(dropped.raster.is_none());
        let (_, raster) = text.raster.as_ref().expect("the glyphs");
        let (w, h) = raster.size_px();
        assert_eq!(
            dropped.not_made,
            Some(RasterError::PastBounds {
                width: w + 2 * 133,
                height: h + 2 * 133
            })
        );
        assert_eq!(text.not_made, None);
        assert_eq!(worker.accounts().shadows_dropped, 1);
        assert_eq!(worker.accounts().in_flight, Usage::default());
    }

    /// The work area's idle time (the store rule beside J-8466's keep): once the worker has
    /// waited [`WorkerLimits::shadow_work_idle`] with no request, it lets go of the work area
    /// a mask left, its accounts show none and the wake is called (the loop's census follows
    /// it); the next mask takes a work area again and is the same mask.
    #[test]
    fn the_shadows_work_area_is_let_go_of_when_the_worker_idles() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let woken = Arc::new(AtomicUsize::new(0));
        let counted = woken.clone();
        let limits = WorkerLimits {
            shadow_work_idle: Duration::from_millis(50),
            ..WorkerLimits::default()
        };
        let mut worker = TextWorker::spawn_waking(
            library(),
            limits,
            Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        )
        .expect("a worker");
        let shadow = TextRequest {
            raster: Some(RasterSpec {
                scale: Scale120::from_wire(240).unwrap(),
                paint: RasterPaint::Shadow(crate::ShadowSpec::new(8.0, 2.0)),
                subpixel_x: 0,
            }),
            ..shape_only("kokeWM")
        };
        // Woken once for the fonts and once a result, and once a work area let go of.
        let woken_at_least = |count: usize| {
            for _ in 0..10_000 {
                if woken.load(Ordering::SeqCst) >= count {
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            panic!("woken {} times, not {count}", woken.load(Ordering::SeqCst));
        };
        worker.request(slot(1, 0), shadow.clone());
        let (results, _) = take(&mut worker, 1);
        let (_, first) = results[0].raster.as_ref().expect("a mask");
        let first = first.clone();
        wait_for(&worker, |a| a.shadow_work == Usage::default());
        woken_at_least(3);

        worker.request(slot(1, 0), shadow);
        let (again, _) = take(&mut worker, 1);
        assert_eq!(again[0].raster.as_ref().map(|(_, r)| r), Some(&first));
        wait_for(&worker, |a| a.shadow_work == Usage::default());
        woken_at_least(5);
    }

    /// The wave 4b audit (C-16, `poll`'s doc): while the worker shapes a request (held there
    /// by a gate), a request and a poll on the main side return at once: the main side never
    /// waits for the worker's work (the loop budget's CPU time would not see such a wait).
    #[test]
    fn a_request_and_a_poll_return_while_the_worker_shapes() {
        let held = Arc::new(Gate::default());
        let mut library = library();
        library.shape_gate = Some(held.clone());
        let mut worker = TextWorker::spawn(library, WorkerLimits::default()).expect("a worker");
        worker.request(slot(1, 0), with_raster("kokeWM"));
        for _ in 0..10_000 {
            if held.reached() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(held.reached(), "the worker shapes");
        let (done, answered) = std::sync::mpsc::channel();
        let main = std::thread::spawn(move || {
            worker.request(slot(2, 0), shape_only("loop"));
            let polled = worker.poll();
            done.send(polled.results.len()).expect("the test waits");
            worker
        });
        let answered = answered.recv_timeout(Duration::from_secs(5));
        held.open();
        let worker = main.join().expect("the main side");
        assert_eq!(answered, Ok(0), "the main side waited for the shaping");
        assert!(worker.is_alive());
    }

    /// CP-M6-3 G3-2: a worker spawned with a wake calls it once the fonts are loaded and
    /// once each result is queued, so that the main loop wakes for them.
    #[test]
    fn the_wake_is_called_when_fonts_or_a_result_wait_for_a_poll() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let woken = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new(Gate::default());
        let mut library = library();
        library.gate = Some(gate.clone());
        let counted = woken.clone();
        let mut worker = TextWorker::spawn_waking(
            library,
            WorkerLimits::default(),
            Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        )
        .expect("a worker");
        let wait_woken = |at_least: usize| {
            for _ in 0..10_000 {
                if woken.load(Ordering::SeqCst) >= at_least {
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            panic!(
                "not woken {at_least} times: {}",
                woken.load(Ordering::SeqCst)
            );
        };
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(woken.load(Ordering::SeqCst), 0, "nothing to take yet");
        gate.open();
        wait_woken(1);
        assert!(worker.poll().fonts.is_some(), "woken for the fonts");
        worker.request(slot(1, 0), with_raster("kokeWM"));
        wait_woken(2);
        assert_eq!(worker.poll().results.len(), 1, "woken for the result");
        assert_eq!(woken.load(Ordering::SeqCst), 2, "once each");
    }

    #[test]
    fn the_latest_request_of_a_slot_replaces_the_older() {
        let (mut worker, gate) = gated(WorkerLimits::default());
        worker.request(slot(1, 0), shape_only("a"));
        worker.request(slot(1, 0), shape_only("ab"));
        worker.request(slot(2, 0), shape_only("other"));
        let last = worker.request(slot(1, 0), shape_only("abc"));
        assert_eq!(worker.accounts().requests.count, 2, "replaced in the queue");
        gate.open();
        let (results, _) = take(&mut worker, 2);
        let ours: Vec<_> = results.iter().filter(|r| r.slot == slot(1, 0)).collect();
        assert_eq!(ours.len(), 1);
        assert_eq!(ours[0].request, last);
        assert_eq!(
            ours[0].key,
            ShapeKey::new("abc", &style(), 400.0, worker.font_epoch())
        );
        assert!(worker.poll().results.is_empty());
    }

    #[test]
    fn a_full_request_queue_drops_the_oldest() {
        let limits = WorkerLimits {
            requests: Bound {
                count: 2,
                bytes: usize::MAX,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        worker.request(slot(1, 0), shape_only("one"));
        worker.request(slot(2, 0), shape_only("two"));
        worker.request(slot(3, 0), shape_only("three"));
        assert_eq!(worker.accounts().requests.count, 2);
        let polled = worker.poll();
        assert_eq!(polled.dropped, [slot(1, 0)], "asked again later");
        gate.open();
        let (results, _) = take(&mut worker, 2);
        let mut slots: Vec<_> = results.iter().map(|r| r.slot).collect();
        slots.sort();
        assert_eq!(slots, [slot(2, 0), slot(3, 0)]);

        // The bytes bound too: a request alone always passes.
        let limits = WorkerLimits {
            requests: Bound {
                count: 256,
                bytes: 1,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        worker.request(slot(1, 0), shape_only("one"));
        worker.request(slot(2, 0), shape_only("two"));
        assert_eq!(worker.accounts().requests.count, 1);
        assert_eq!(worker.poll().dropped, [slot(1, 0)]);
        gate.open();
        let (results, _) = take(&mut worker, 1);
        assert_eq!(results[0].slot, slot(2, 0));
    }

    #[test]
    fn superseded_and_cancelled_results_are_not_taken() {
        let (mut worker, gate) = gated(WorkerLimits::default());
        gate.open();
        worker.request(slot(1, 0), shape_only("old"));
        wait_for(&worker, |a| a.results.count == 1);
        let new = worker.request(slot(1, 0), shape_only("new"));
        let (results, _) = take(&mut worker, 1);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].request, new);

        worker.request(slot(2, 0), shape_only("cancelled"));
        worker.request(slot(3, 0), shape_only("unmapped a"));
        worker.request(slot(3, 1), shape_only("unmapped b"));
        wait_for(&worker, |a| a.results.count == 3);
        worker.cancel(slot(2, 0));
        worker.cancel_owner(3);
        assert!(worker.poll().results.is_empty());
        let accounts = worker.accounts();
        assert_eq!(accounts.results, Usage::default());
        assert_eq!(accounts.requests, Usage::default());
    }

    #[test]
    fn the_result_queue_holds_the_worker_back() {
        let limits = WorkerLimits {
            results: Bound {
                count: 1,
                bytes: usize::MAX,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        for owner in 1..=3 {
            worker.request(slot(owner, 0), with_raster("kokeWM"));
        }
        gate.open();
        wait_for(&worker, |a| a.results.count == 1 && a.in_flight.count == 1);
        std::thread::sleep(Duration::from_millis(20));
        let accounts = worker.accounts();
        assert_eq!(accounts.results.count, 1, "the worker waits for room");
        assert_eq!(accounts.requests.count, 3);
        let mut taken = 0;
        while taken < 3 {
            let polled = worker.poll();
            assert!(polled.results.len() <= 1);
            assert!(worker.accounts().results.count <= 1);
            taken += polled.results.len();
            std::thread::sleep(Duration::from_millis(1));
        }

        // The bytes too: a result alone always passes.
        let limits = WorkerLimits {
            results: Bound {
                count: 64,
                bytes: 1,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        worker.request(slot(1, 0), with_raster("one"));
        worker.request(slot(2, 0), with_raster("two"));
        gate.open();
        wait_for(&worker, |a| a.results.count == 1 && a.in_flight.bytes > 0);
        assert_eq!(
            worker.accounts().in_flight.count,
            1,
            "the raster is reserved"
        );
        let (results, _) = take(&mut worker, 2);
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn poll_takes_within_its_budget_and_turns_by_owner() {
        let limits = WorkerLimits {
            take: Bound {
                count: 2,
                bytes: usize::MAX,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        for (owner, run) in [(1, 0), (1, 1), (1, 2), (2, 0), (3, 0)] {
            worker.request(slot(owner, run), shape_only(&format!("{owner} {run}")));
        }
        gate.open();
        wait_for(&worker, |a| a.results.count == 5);
        let mut polls = Vec::new();
        for _ in 0..3 {
            polls.push(
                worker
                    .poll()
                    .results
                    .iter()
                    .map(|r| r.slot)
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(
            polls,
            [
                vec![slot(1, 0), slot(2, 0)],
                vec![slot(3, 0), slot(1, 1)],
                vec![slot(1, 2)],
            ]
        );

        // The bytes budget: at least one result each time.
        let limits = WorkerLimits {
            take: Bound {
                count: 16,
                bytes: 1,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        worker.request(slot(1, 0), with_raster("one"));
        worker.request(slot(2, 0), with_raster("two"));
        gate.open();
        wait_for(&worker, |a| a.results.count == 2);
        assert_eq!(worker.poll().results.len(), 1);
        assert_eq!(worker.poll().results.len(), 1);
    }

    #[test]
    fn a_font_reload_advances_the_epoch_and_drops_older_results() {
        let (mut worker, gate) = gated(WorkerLimits::default());
        gate.open();
        worker.request(slot(1, 0), shape_only("kokeWM"));
        wait_for(&worker, |a| a.results.count == 1);
        let first = worker.font_epoch();
        worker.reload_fonts();
        // The reload may load before the next poll (it does nearly always after the pause),
        // whose fonts event is then the new epoch's (J-4655's race).
        std::thread::sleep(Duration::from_millis(300));
        let after = worker.poll();
        assert!(after.results.is_empty(), "shaped with the old fonts");
        worker.request(slot(1, 0), shape_only("kokeWM"));
        let (results, mut fonts) = take(&mut worker, 1);
        fonts.extend(after.fonts);
        assert!(worker.font_epoch() > first);
        assert!(fonts.iter().any(|f| f.epoch == worker.font_epoch()));
        assert_eq!(results[0].key.epoch(), worker.font_epoch());
    }

    /// Another library (`[ui]`'s families changed): its fonts are the next epoch's, and the
    /// results from then on are shaped with them (`sans-serif` as Noto Sans CJK JP, whose
    /// Latin letters are narrower than Noto Sans').
    #[test]
    fn loading_another_library_loads_its_fonts_at_a_new_epoch() {
        let mut worker = TextWorker::spawn(library(), WorkerLimits::default()).expect("a worker");
        worker.request(slot(1, 0), shape_only("kokeWM"));
        let (before, _) = take(&mut worker, 1);
        let first = worker.font_epoch();
        let cjk = Families {
            sans_serif: Some("Noto Sans CJK JP".into()),
            ..Families::default()
        };
        worker.load_fonts(library().with_families(cjk));
        let mut fonts = Vec::new();
        for _ in 0..10_000 {
            fonts.extend(worker.poll().fonts);
            if !fonts.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(fonts.len(), 1, "one load: {fonts:?}");
        assert!(fonts[0].epoch > first);
        worker.request(slot(1, 0), shape_only("kokeWM"));
        let (after, _) = take(&mut worker, 1);
        assert_eq!(after[0].key.epoch(), fonts[0].epoch);
        let (noto, cjk) = (
            before[0].metrics.natural_width,
            after[0].metrics.natural_width,
        );
        assert!(cjk < noto - 1.0, "the other family's: {noto} then {cjk}");
    }

    #[test]
    fn measure_answers_from_what_came_back() {
        let (mut worker, gate) = gated(WorkerLimits::default());
        let before = worker.measure("kokeWM", &style(), 400.0);
        assert_eq!(
            before,
            Measure {
                width: 0.0,
                height: 25.0,
                baseline: before.baseline,
                exact: false
            }
        );
        gate.open();
        worker.request(slot(1, 0), shape_only("kokeWM"));
        let (results, _) = take(&mut worker, 1);
        let metrics = &results[0].metrics;
        let exact = worker.measure("kokeWM", &style(), 400.0);
        assert_eq!(
            exact,
            Measure {
                width: metrics.width,
                height: metrics.height,
                baseline: metrics.baseline,
                exact: true
            }
        );
        let narrow = worker.measure("kokeWM", &style(), 10.0);
        assert!(!narrow.exact);
        assert_eq!(narrow.width, 10.0, "the natural width within the room");
        assert_eq!(narrow.height, metrics.height);
        let accounts = worker.accounts();
        assert_eq!(accounts.requests, Usage::default());
        assert_eq!(accounts.in_flight, Usage::default());
        assert_eq!(accounts.results, Usage::default());
        assert!(accounts.shapes.count >= 1 && accounts.fonts.count >= 1);
    }

    /// CP-M6-2's D2-04 (J-3687), case A: the latest request of the slot at the front grows
    /// past the bytes bound in its place; the oldest other waiting request is dropped, not
    /// none.
    #[test]
    fn a_front_request_grown_past_the_bytes_drops_the_oldest_other() {
        let bound = 2 * REQUEST_BYTES + 2 + 50;
        let limits = WorkerLimits {
            requests: Bound {
                count: 256,
                bytes: bound,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        worker.request(slot(1, 0), shape_only("a"));
        worker.request(slot(2, 0), shape_only("b"));
        assert_eq!(worker.accounts().requests.count, 2, "both fit");
        let grown = worker.request(slot(1, 0), shape_only(&"a".repeat(100)));
        let (accounts, dropped) = (worker.accounts(), worker.poll().dropped);
        // Opened before the assertions: a failing one drops the worker, which joins its
        // thread, still waiting at the gate otherwise.
        gate.open();
        assert!(
            accounts.requests.bytes <= bound,
            "within the bytes bound: {accounts:?}"
        );
        assert_eq!(accounts.requests.count, 1);
        assert_eq!(dropped, [slot(2, 0)], "asked again later");
        let (results, _) = take(&mut worker, 1);
        assert_eq!(results[0].request, grown);
    }

    /// D2-04, case B: a request behind the front grows past the bytes bound; the front one,
    /// the oldest other, is dropped.
    #[test]
    fn a_request_behind_the_front_grown_past_the_bytes_drops_the_front() {
        let bound = 2 * REQUEST_BYTES + 2 + 50;
        let limits = WorkerLimits {
            requests: Bound {
                count: 256,
                bytes: bound,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(limits);
        worker.request(slot(1, 0), shape_only("a"));
        worker.request(slot(2, 0), shape_only("b"));
        let grown = worker.request(slot(2, 0), shape_only(&"b".repeat(100)));
        let (accounts, dropped) = (worker.accounts(), worker.poll().dropped);
        gate.open();
        assert!(accounts.requests.bytes <= bound, "{accounts:?}");
        assert_eq!(accounts.requests.count, 1);
        assert_eq!(dropped, [slot(1, 0)]);
        let (results, _) = take(&mut worker, 1);
        assert_eq!(results[0].request, grown);
    }

    /// U3's review minor (J-3770): a subpixel offset past 3 is taken modulo 4 when it is
    /// asked for, so that the result's key is the one an offset of 0..=3 gives.
    #[test]
    fn a_subpixel_offset_is_keyed_modulo_four() {
        let (mut worker, gate) = gated(WorkerLimits::default());
        gate.open();
        let spec = |subpixel_x| RasterSpec {
            scale: Scale120::from_wire(180).unwrap(),
            paint: RasterPaint::Color([255; 4]),
            subpixel_x,
        };
        let mut wide = with_raster("kokeWM");
        wide.raster = Some(spec(6));
        worker.request(slot(1, 0), wide);
        let mut canonical = with_raster("kokeWM");
        canonical.raster = Some(spec(2));
        worker.request(slot(2, 0), canonical);
        let (results, _) = take(&mut worker, 2);
        let raster = |owner| {
            results
                .iter()
                .find(|r| r.slot.owner == owner)
                .and_then(|r| r.raster.as_ref())
                .expect("a raster")
        };
        let ((wide_key, wide), (key, canonical)) = (raster(1), raster(2));
        assert_eq!(wide_key.spec.subpixel_x, 2);
        assert_eq!(wide_key, key);
        assert_eq!(wide, canonical);
    }

    /// J-4814, CP-M6-4's second run: a library of no faces at all (an empty `--font-dir`, a
    /// machine without fonts) sets every run empty, without glyphs or width, on the line's
    /// height (cosmic-text's shaping would panic on the worker's thread): the worker lives on,
    /// and fonts loaded later set the text again.
    #[test]
    fn a_library_of_no_faces_sets_runs_empty_and_the_worker_lives_on() {
        let none = FontLibrary::from_dirs(
            [Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/no-fonts-here")],
            "ja-JP",
        );
        let mut worker = TextWorker::spawn(none, WorkerLimits::default()).expect("a worker");
        worker.request(slot(1, 0), with_raster("kokeWM"));
        let (results, fonts) = take(&mut worker, 1);
        assert_eq!(fonts.first().map(|f| f.faces), Some(0), "{fonts:?}");
        assert_eq!(results[0].metrics.width, 0.0);
        assert_eq!(results[0].metrics.height, style().line_height());
        assert!(worker.is_alive(), "the worker lives on");

        worker.load_fonts(library());
        for _ in 0..10_000 {
            let polled = worker.poll();
            if polled.fonts.iter().any(|f| f.faces > 0) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        worker.request(slot(1, 0), with_raster("kokeWM"));
        let (results, _) = take(&mut worker, 1);
        assert!(results[0].metrics.width > 0.0, "{:?}", results[0].metrics);
        assert!(worker.is_alive());
    }

    /// The runs a copy's equality is checked on: those asked for, one never asked for, each
    /// in its own room, in a narrow room, without a room limit and in a room of no width.
    fn measured_alike(worker: &TextWorker, copy: &LearnedMeasures, texts: &[&str]) {
        let rooms = [400.0, 10.0, f32::INFINITY, 0.0, f32::NAN];
        for text in texts.iter().chain(&["never asked"]) {
            for room in rooms {
                let main = worker.measure(text, &style(), room);
                let theirs = copy.measure(text, &style(), room);
                assert!(
                    main == theirs || (main.width.is_nan() && theirs.width.is_nan()),
                    "{text:?} in {room}: {main:?} and the copy's {theirs:?}"
                );
            }
        }
        assert_eq!(copy.epoch(), worker.font_epoch());
    }

    /// m7-plan C16-3: a copy of the learned measures that applies each poll's diff
    /// ([`TextWorker::last_learned`]), in order, measures as the worker's own (exact, the
    /// natural width within a room, none yet), across polls that take one result at a
    /// time, polls that learn nothing, and a reload of the fonts (a new epoch).
    #[test]
    fn a_copy_fed_each_poll_s_diff_measures_as_the_worker() {
        let one_at_a_time = WorkerLimits {
            take: Bound {
                count: 1,
                bytes: usize::MAX,
            },
            ..WorkerLimits::default()
        };
        let (mut worker, gate) = gated(one_at_a_time);
        let mut copy = LearnedMeasures::default();
        let texts = ["kokeWM", "a title", "タイトル", "x"];
        measured_alike(&worker, &copy, &texts);
        let feed = |worker: &mut TextWorker, copy: &mut LearnedMeasures| {
            let polled = worker.poll();
            let diff = worker.last_learned();
            assert_eq!(diff.len(), polled.results.len(), "what the poll took");
            copy.apply(diff);
            polled.results.len()
        };
        assert_eq!(feed(&mut worker, &mut copy), 0);
        measured_alike(&worker, &copy, &texts);
        gate.open();
        for (run, text) in texts.iter().enumerate() {
            worker.request(slot(1, run as u32), shape_only(text));
        }
        let mut taken = 0;
        for _ in 0..10_000 {
            taken += feed(&mut worker, &mut copy);
            measured_alike(&worker, &copy, &texts);
            if taken == texts.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(taken, texts.len());
        assert!(worker.measure("kokeWM", &style(), 400.0).exact);

        worker.reload_fonts();
        let before = worker.font_epoch();
        for _ in 0..10_000 {
            feed(&mut worker, &mut copy);
            if worker.font_epoch() > before {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(worker.font_epoch() > before, "the fonts loaded again");
        measured_alike(&worker, &copy, &texts);
        assert!(
            !worker.measure("kokeWM", &style(), 400.0).exact,
            "a new epoch's"
        );
        worker.request(slot(1, 0), shape_only("kokeWM"));
        for _ in 0..10_000 {
            if feed(&mut worker, &mut copy) > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        measured_alike(&worker, &copy, &texts);
        assert!(worker.measure("kokeWM", &style(), 400.0).exact);
    }

    /// A copy started from the worker's learned measures whole, then fed the later polls'
    /// diffs, measures as the worker's own.
    #[test]
    fn a_copy_started_from_the_whole_measures_then_fed_measures_as_the_worker() {
        let mut worker = TextWorker::spawn(library(), WorkerLimits::default()).expect("a worker");
        worker.request(slot(1, 0), shape_only("kokeWM"));
        take(&mut worker, 1);
        let mut copy = worker.learned_measures().clone();
        measured_alike(&worker, &copy, &["kokeWM", "late"]);
        worker.request(slot(1, 1), shape_only("late"));
        for _ in 0..10_000 {
            let polled = worker.poll();
            copy.apply(worker.last_learned());
            if !polled.results.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        measured_alike(&worker, &copy, &["kokeWM", "late"]);
        assert!(copy.measure("late", &style(), 400.0).exact);
    }

    /// The learned measures' bound: the oldest learned go first (a key learned again stays
    /// where it was first learned), and a copy fed the diffs forgets the same ones.
    #[test]
    fn a_copy_forgets_what_the_table_forgets() {
        let epoch = FontEpoch::NONE.next();
        let metrics = |n: usize| ShapeMetrics {
            id: crate::shape::ShapeId::for_tests(n as u64),
            width: n as f32,
            natural_width: n as f32 + 0.5,
            height: 25.0,
            baseline: 20.0,
            ellipsized: false,
            missing_glyphs: false,
        };
        let key = |n: usize| ShapeKey::new(&format!("run {n}"), &style(), 400.0, epoch);
        let mut main = LearnedMeasures::default();
        let mut copy = LearnedMeasures::default();
        let total = MEASURES + MEASURES / 2;
        for chunk in (0..total).collect::<Vec<_>>().chunks(97) {
            // Every chunk learns the first key again too.
            let learned: Vec<(ShapeKey, ShapeMetrics)> = chunk
                .iter()
                .map(|&n| (key(n), metrics(n)))
                .chain([(key(0), metrics(0))])
                .collect();
            let diff = main.learn(epoch, learned.iter().map(|(k, m)| (k, m)));
            copy.apply(&diff);
        }
        for n in (0..total).step_by(7).chain([1, MEASURES / 2, total - 1]) {
            let text = format!("run {n}");
            for room in [400.0, 10.0, f32::INFINITY] {
                assert_eq!(
                    main.measure(&text, &style(), room),
                    copy.measure(&text, &style(), room),
                    "run {n} in {room}"
                );
            }
        }
        assert!(
            !main.measure("run 1", &style(), 400.0).exact,
            "the oldest went"
        );
        assert!(
            main.measure(&format!("run {}", total - 1), &style(), 400.0)
                .exact
        );
        assert_eq!(main.len(), MEASURES);
        assert_eq!(copy.len(), MEASURES);
    }

    /// A learning is numbered: a diff tells how many learnings its table held before and
    /// after it, so that a copy knows a diff it holds already from one it missed; a poll
    /// that changes nothing (no shape, the same font epoch) is no learning.
    #[test]
    fn a_diff_tells_the_learnings_before_and_after_it() {
        let epoch = FontEpoch::NONE.next();
        let metrics = ShapeMetrics {
            id: crate::shape::ShapeId::for_tests(1),
            width: 10.0,
            natural_width: 10.0,
            height: 25.0,
            baseline: 20.0,
            ellipsized: false,
            missing_glyphs: false,
        };
        let key = ShapeKey::new("run", &style(), 400.0, epoch);
        let mut main = LearnedMeasures::default();
        assert_eq!(main.learnings(), 0);
        let none = main.learn(FontEpoch::NONE, std::iter::empty());
        assert_eq!((none.before(), none.after()), (0, 0), "nothing changed");
        let fonts = main.learn(epoch, std::iter::empty());
        assert_eq!((fonts.before(), fonts.after()), (0, 1), "a new font epoch");
        let shape = main.learn(epoch, [(&key, &metrics)]);
        assert_eq!((shape.before(), shape.after()), (1, 2), "a shape");
        assert_eq!(main.learnings(), 2);
        let mut copy = LearnedMeasures::default();
        for diff in [&none, &fonts, &shape] {
            copy.apply(diff);
        }
        assert_eq!(copy.learnings(), main.learnings());
        assert_eq!(main.clone().learnings(), 2, "a clone holds the count");
    }
}
