// SPDX-License-Identifier: GPL-3.0-or-later
//! The live cursors' rasters off the main loop (m8-plan 3.2, J-8468): a job is a scene's items
//! at a scale, with the declared images they name; a runner keeps one waiting job a key (a
//! cursor at a scale), a newer request taking the place of the one that waits (the latest
//! wins), and hands the rasters back at a later poll, each with its request's number.
//!
//! | Runner | Where it rasterizes |
//! |---|---|
//! | [`WorkerRaster`] | a thread of its own (koke-ui's keyed worker), started at the first request, and started anew after its thread ended (a job that panicked) at most [`MAX_RESTARTS`] times a session; the end is seen at the next poll or request, and the requests the thread held are lost ([`RasterRunner::epoch`]: they are asked again); past them none: the requests are dropped and the cursors keep the pictures they have |
//! | `HeldRaster` (tests) | in the request, or, held, when the test lets the waiting jobs run |
//!
//! The main loop keeps the motion, the scene and the hand-off; a picture shows from the frame
//! after its request (`super::pictures`).

use std::time::Duration;

use koke_geom::Scale120;
use koke_time::Clock as _;
use koke_ui::{Item, LayoutJob, LayoutWorker};

use super::declared::CursorId;
use super::look::{ImageSource, Raster, raster};
use crate::app::clock::MonotonicClock;
use crate::app::policy::images::{ImageView, SharedImage};

/// The most times an ended worker starts anew in a session (as the layout worker's).
pub(crate) const MAX_RESTARTS: u32 = 3;

/// Whose a raster is: a cursor's declaration's (its id, and a number of its own) at a scale.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RasterKey {
    pub(crate) cursor: CursorId,
    pub(crate) generation: u64,
    pub(crate) scale: Scale120,
}

/// What a raster draws: a tree's scene's items, the tree's size (logical px), the scale, and
/// the images the items name.
#[derive(Debug)]
pub(crate) struct RasterJob {
    pub(crate) items: Vec<Item>,
    pub(crate) size: (u32, u32),
    pub(crate) scale: Scale120,
    pub(crate) images: Vec<SharedImage>,
}

impl RasterJob {
    fn rasterize(self) -> RasterOut {
        let started = MonotonicClock.now();
        let raster = raster(&self.items, self.size, self.scale, &self.images[..]);
        RasterOut {
            items: self.items,
            raster,
            took: MonotonicClock.now().saturating_duration_since(started),
        }
    }
}

/// What a job made: the items it drew, its raster, and how long it took.
#[derive(Debug)]
pub(crate) struct RasterOut {
    pub(crate) items: Vec<Item>,
    pub(crate) raster: Raster,
    pub(crate) took: Duration,
}

/// A finished job: its key and its request's number with what it made.
#[derive(Debug)]
pub(crate) struct RasterDone {
    pub(crate) key: RasterKey,
    pub(crate) number: u64,
    pub(crate) out: RasterOut,
}

impl ImageSource for [SharedImage] {
    fn image(&self, key: &[u8]) -> Option<ImageView<'_>> {
        self.iter()
            .find(|image| image.key().as_bytes() == key)
            .map(SharedImage::view)
    }
}

impl LayoutJob for RasterJob {
    type Done = RasterOut;
    type Kept = ();
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), _: &mut ()) -> RasterOut {
        self.rasterize()
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// Rasterizes the live cursors' pictures (the table of [`self`](self)).
pub(crate) trait RasterRunner: std::fmt::Debug {
    /// Asks for `job`'s raster under `key`, numbered `number` (rising for a key), in place of
    /// a request of `key` that waits.
    fn request(&mut self, key: RasterKey, number: u64, job: RasterJob);
    /// The rasters finished since the last poll, at most one a key (its newest).
    fn poll(&mut self) -> Vec<RasterDone>;
    /// Forgets `key`'s waiting request and its rasters not polled.
    fn cancel(&mut self, key: RasterKey);
    /// Whether a raster requested may still come (no: it ended for good).
    fn runs(&self) -> bool;
    /// Rises when the requests that waited are lost (a thread that ended): a request made
    /// before it rose never comes, and is asked again.
    fn epoch(&self) -> u64;
    /// The held runner of a test, to let its jobs run (`None`: another runner).
    #[cfg(test)]
    fn held(&mut self) -> Option<&mut HeldRaster> {
        None
    }
}

/// The runner on a thread of its own (the table of [`self`](self)), of the jobs `J` (a test's
/// own job beside the app's, as the layout worker's).
pub(crate) struct WorkerRaster<J: LayoutJob = RasterJob> {
    worker: Option<LayoutWorker<RasterKey, J>>,
    restarts: u32,
    /// None runs from now on.
    stopped: bool,
    /// The times the requests that waited were lost with an ended thread.
    epoch: u64,
}

impl Default for WorkerRaster {
    fn default() -> Self {
        Self::new()
    }
}

impl<J: LayoutJob> std::fmt::Debug for WorkerRaster<J> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerRaster")
            .field("running", &self.worker.is_some())
            .field("restarts", &self.restarts)
            .field("stopped", &self.stopped)
            .field("epoch", &self.epoch)
            .finish()
    }
}

impl<J> WorkerRaster<J>
where
    J: LayoutJob<Done = RasterOut, Held = ()> + From<RasterJob>,
{
    /// No worker yet: the first request starts it.
    fn new() -> Self {
        Self {
            worker: None,
            restarts: 0,
            stopped: false,
            epoch: 0,
        }
    }

    /// Blocks until a raster is finished or `timeout` passes; whether one is.
    #[cfg(test)]
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        self.worker.as_ref().is_some_and(|w| w.wait(timeout))
    }

    /// Whether its worker's thread ended (a job panicked) and it was not let go yet.
    fn ended(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_alive())
    }

    /// Lets go of a worker whose thread ended (a job panicked), counted a restart: the
    /// requests it held are lost (the epoch rises); past [`MAX_RESTARTS`] none runs from now
    /// on.
    fn reap(&mut self) {
        if !self.ended() {
            return;
        }
        // What the ended worker still held is small (items and rasters): dropped here.
        drop(self.worker.take().map(LayoutWorker::into_leftovers));
        self.epoch += 1;
        self.restarts += 1;
        if self.restarts > MAX_RESTARTS {
            self.stopped = true;
            tracing::warn!(
                restarts = MAX_RESTARTS,
                "the cursor raster worker ended again: live cursors keep their pictures"
            );
        } else {
            tracing::warn!(
                restarts = self.restarts,
                "the cursor raster worker ended: it starts anew"
            );
        }
    }

    /// The worker that runs, started (anew) if none does and it may.
    fn running(&mut self) -> Option<&LayoutWorker<RasterKey, J>> {
        self.reap();
        if self.worker.is_none() && !self.stopped {
            match LayoutWorker::spawn_named("koke-cursor-raster") {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => {
                    self.stopped = true;
                    tracing::warn!(%e, "no cursor raster worker: live cursors keep their pictures");
                }
            }
        }
        self.worker.as_ref()
    }
}

impl<J> RasterRunner for WorkerRaster<J>
where
    J: LayoutJob<Done = RasterOut, Held = ()> + From<RasterJob>,
{
    fn request(&mut self, key: RasterKey, number: u64, job: RasterJob) {
        if let Some(worker) = self.running() {
            // Past MAX_WAITING_LAYOUTS keys (never: a key is a cursor at an output's scale)
            // the job is dropped, as a request superseded.
            let _ = worker.request(key, number, J::from(job));
        }
    }

    fn poll(&mut self) -> Vec<RasterDone> {
        // What it finished before its thread ended is taken first.
        let done = self
            .worker
            .as_ref()
            .map(|w| {
                w.poll()
                    .into_iter()
                    .map(|done| RasterDone {
                        key: done.key,
                        number: done.revision,
                        out: done.result,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.reap();
        done
    }

    fn cancel(&mut self, key: RasterKey) {
        if let Some(worker) = &self.worker {
            worker.cancel(&key);
        }
    }

    fn runs(&self) -> bool {
        !self.stopped
    }

    fn epoch(&self) -> u64 {
        self.epoch
    }
}

/// A test's runner: it rasterizes in the request (the raster is polled at the next poll), or,
/// while held, keeps the latest job of each key until the test lets them run.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct HeldRaster {
    hold: bool,
    waiting: Vec<(RasterKey, u64, RasterJob)>,
    done: Vec<RasterDone>,
    /// The jobs it ran.
    pub(crate) ran: usize,
}

#[cfg(test)]
impl HeldRaster {
    /// Keeps the jobs from now on until [`Self::run`] (`hold`), or runs them in their request.
    pub(crate) fn hold(&mut self, hold: bool) {
        self.hold = hold;
    }

    /// Runs the jobs that wait, in their order.
    pub(crate) fn run(&mut self) {
        for (key, number, job) in std::mem::take(&mut self.waiting) {
            self.finish(key, number, job);
        }
    }

    /// Whether a job waits.
    pub(crate) fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn finish(&mut self, key: RasterKey, number: u64, job: RasterJob) {
        self.ran += 1;
        let out = job.rasterize();
        self.done.retain(|d| d.key != key);
        self.done.push(RasterDone { key, number, out });
    }
}

#[cfg(test)]
impl RasterRunner for HeldRaster {
    fn request(&mut self, key: RasterKey, number: u64, job: RasterJob) {
        self.waiting.retain(|(k, ..)| *k != key);
        if self.hold {
            self.waiting.push((key, number, job));
        } else {
            self.finish(key, number, job);
        }
    }

    fn poll(&mut self) -> Vec<RasterDone> {
        std::mem::take(&mut self.done)
    }

    fn cancel(&mut self, key: RasterKey) {
        self.waiting.retain(|(k, ..)| *k != key);
        self.done.retain(|d| d.key != key);
    }

    fn runs(&self) -> bool {
        true
    }

    fn epoch(&self) -> u64 {
        0
    }

    fn held(&mut self) -> Option<&mut HeldRaster> {
        Some(self)
    }
}

/// The runner a session uses: a worker's thread; a test's, the held runner.
pub(crate) fn runner() -> Box<dyn RasterRunner> {
    #[cfg(test)]
    let runner = HeldRaster::default();
    #[cfg(not(test))]
    let runner = WorkerRaster::default();
    Box::new(runner)
}

#[cfg(test)]
mod tests;
