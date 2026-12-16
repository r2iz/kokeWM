// SPDX-License-Identifier: GPL-3.0-or-later
//! A live cursor's pictures at each scale (m8-plan 3.2, J-8436, J-8468): the two most recent
//! rasters by the scene items they show, so that the same items are the same picture (one
//! `Rc`) whichever output asks and in whichever order (two outputs at different times do not
//! rasterize again and again), and the request for items it has no picture of, one a scale on
//! the raster runner (`super::raster`: the latest wins).
//!
//! | An output asks for a scene's items at a scale | It gets |
//! |---|---|
//! | of one of the two recent pictures | that picture, current |
//! | of none of them, while the scale has one | the newest, behind; the items are requested, unless they are what waits (and was not lost with the runner's thread: [`RasterRunner::epoch`]) |
//! | of none, the scale having none yet (its first) | the items' raster made now on the loop, current (as a still tree's first) |
//! | of none, no runner running (it ended for good) | the newest, as current: nothing more comes |
//!
//! A raster taken in ([`LivePictures::take`]) is recent from then on; the requests it came after
//! that never came are counted skipped ([`RasterCounts`]). What it holds is bounded: two
//! pictures a scale an output draws at ([`LivePictures::retain_scales`]), one while the cursor
//! does not show ([`LivePictures::hidden`]); its pictures are counted in the census
//! (`cursor.policy_pictures`) and go with it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use koke_geom::Scale120;
use koke_resource::census::{Census, Tracked};
use koke_time::Clock as _;
use koke_ui::{Item, Paint};

use super::declared::CursorId;
use super::look::{Picture, raster};
use super::raster::{RasterDone, RasterJob, RasterKey, RasterRunner};
use crate::app::census_keys::CURSOR_POLICY_PICTURES;
use crate::app::clock::MonotonicClock;
use crate::app::policy::images::{ImageKey, ImageStore, SharedImage};

/// The pictures kept of a scale while the cursor shows.
const RECENT: usize = 2;

/// What the rasters of the live cursors did (`kokectl debug ui`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RasterCounts {
    /// The rasters made (on the runner, and the first of a scale on the loop).
    pub(crate) rasters: u64,
    /// The requests a later one took the place of before their raster was taken in (one lost
    /// with the runner's thread too).
    pub(crate) skipped: u64,
    /// The longest raster, µs.
    pub(crate) longest_us: u64,
    /// The last raster's pixels walked, summed over its items (px·item): its work.
    pub(crate) walked: u64,
}

impl RasterCounts {
    /// A raster was made in `took`, walking `walked` px·item.
    pub(crate) fn rastered(&mut self, took: Duration, walked: u64) {
        self.rasters += 1;
        self.longest_us = self
            .longest_us
            .max(u64::try_from(took.as_micros()).unwrap_or(u64::MAX));
        self.walked = walked;
    }
}

/// A picture an output draws of a live cursor.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    pub(crate) picture: Picture,
    /// Whether it is of the items asked for (else a recent one, while those are rasterized).
    pub(crate) current: bool,
}

/// One live cursor's pictures (the table of [`self`](self)).
#[derive(Debug)]
pub(crate) struct LivePictures {
    cursor: CursorId,
    /// Its keys' own part: no raster of an earlier declaration of its id is taken in.
    generation: u64,
    /// The tree's size, logical px.
    size: (u32, u32),
    census: Census,
    scales: Vec<AtScale>,
}

#[derive(Debug)]
struct AtScale {
    scale: Scale120,
    /// Oldest first.
    recent: Vec<Kept>,
    /// The number of its last request, and of the last raster taken in.
    asked: u64,
    taken: u64,
    /// The items of the request that waits for its raster.
    waiting: Option<Vec<Item>>,
    /// The runner's epoch when the request that waits was made (earlier than the runner's:
    /// that request was lost).
    epoch: u64,
}

#[derive(Debug)]
struct Kept {
    items: Vec<Item>,
    picture: Picture,
    _counted: Tracked,
}

impl LivePictures {
    /// The pictures of cursor `cursor`'s tree of `size` logical px, none yet, counted in
    /// `census`.
    pub(crate) fn new(cursor: CursorId, size: (u32, u32), census: &Census) -> Self {
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        Self {
            cursor,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            size,
            census: census.clone(),
            scales: Vec::new(),
        }
    }

    /// The picture of `items` (its scene at a frame's time) at `scale` (the table of
    /// [`self`](self)), its images read from `images` (shared with the runner's job).
    pub(crate) fn want<T>(
        &mut self,
        scale: Scale120,
        items: &[Item],
        images: &ImageStore<T>,
        runner: &mut dyn RasterRunner,
        counts: &mut RasterCounts,
    ) -> Shown {
        let key = self.key(scale);
        let at = match self.scales.iter().position(|s| s.scale == scale) {
            Some(at) => at,
            None => {
                self.scales.push(AtScale {
                    scale,
                    recent: Vec::new(),
                    asked: 0,
                    taken: 0,
                    waiting: None,
                    epoch: 0,
                });
                self.scales.len() - 1
            }
        };
        let (census, size) = (self.census.clone(), self.size);
        let at = &mut self.scales[at];
        if let Some(kept) = at.recent.iter().find(|k| k.items == items) {
            return Shown {
                picture: kept.picture.clone(),
                current: true,
            };
        }
        let Some(newest) = at.recent.last().map(|k| k.picture.clone()) else {
            let started = MonotonicClock.now();
            let raster = raster(items, size, scale, images);
            let took = MonotonicClock.now().saturating_duration_since(started);
            counts.rastered(took, raster.walked());
            let picture = raster.into_picture();
            at.keep(items.to_vec(), picture.clone(), &census);
            return Shown {
                picture,
                current: true,
            };
        };
        if !runner.runs() {
            return Shown {
                picture: newest,
                current: true,
            };
        }
        if at.waiting.as_deref() != Some(items) || at.epoch != runner.epoch() {
            at.asked += 1;
            at.waiting = Some(items.to_vec());
            let job = RasterJob {
                items: items.to_vec(),
                size,
                scale,
                images: images_of(items, images),
            };
            runner.request(key, at.asked, job);
            at.epoch = runner.epoch();
        }
        Shown {
            picture: newest,
            current: false,
        }
    }

    /// Takes in `done`, a raster of one of its requests: recent from now on (the oldest of
    /// its scale let go past two); the requests before it that never came are skipped. A
    /// raster of another declaration, of a scale let go, or older than one taken is dropped.
    pub(crate) fn take(&mut self, done: RasterDone, counts: &mut RasterCounts) {
        counts.rastered(done.out.took, done.out.raster.walked());
        let census = self.census.clone();
        let Some(at) = self
            .scales
            .iter_mut()
            .find(|s| done.key == key_of(self.cursor, self.generation, s.scale))
        else {
            return;
        };
        if done.number <= at.taken || done.number > at.asked {
            return;
        }
        counts.skipped += done.number - at.taken - 1;
        at.taken = done.number;
        if at.taken == at.asked {
            at.waiting = None;
        }
        let picture = done.out.raster.into_picture();
        at.keep(done.out.items, picture, &census);
    }

    /// Whether a raster it asked for has not come yet at `scale`.
    #[cfg(test)]
    pub(crate) fn behind(&self, scale: Scale120) -> bool {
        self.scales
            .iter()
            .any(|s| s.scale == scale && s.asked > s.taken)
    }

    /// It does not show: each scale keeps its newest picture alone, and its request goes.
    pub(crate) fn hidden(&mut self, runner: &mut dyn RasterRunner) {
        for i in 0..self.scales.len() {
            let key = self.key(self.scales[i].scale);
            let at = &mut self.scales[i];
            let old = at.recent.len().saturating_sub(1);
            at.recent.drain(..old);
            if at.asked > at.taken {
                runner.cancel(key);
                at.taken = at.asked;
                at.waiting = None;
            }
        }
    }

    /// Forgets the scales not in `scales` (those the outputs draw at), and their requests.
    pub(crate) fn retain_scales(&mut self, scales: &[Scale120], runner: &mut dyn RasterRunner) {
        let (cursor, generation) = (self.cursor, self.generation);
        self.scales.retain(|s| {
            let kept = scales.contains(&s.scale);
            if !kept {
                runner.cancel(key_of(cursor, generation, s.scale));
            }
            kept
        });
    }

    /// Forgets its requests (it goes).
    pub(crate) fn cancel(&self, runner: &mut dyn RasterRunner) {
        for at in &self.scales {
            runner.cancel(self.key(at.scale));
        }
    }

    /// The pictures it keeps at `scale`, oldest first.
    #[cfg(test)]
    pub(crate) fn recent(&self, scale: Scale120) -> Vec<Picture> {
        self.scales
            .iter()
            .filter(|s| s.scale == scale)
            .flat_map(|s| s.recent.iter().map(|k| k.picture.clone()))
            .collect()
    }

    fn key(&self, scale: Scale120) -> RasterKey {
        key_of(self.cursor, self.generation, scale)
    }
}

impl AtScale {
    /// Keeps `picture` of `items` as the newest, the oldest let go past [`RECENT`].
    fn keep(&mut self, items: Vec<Item>, picture: Picture, census: &Census) {
        self.recent.retain(|k| k.items != items);
        let counted = census.track_bytes(CURSOR_POLICY_PICTURES, picture.bytes());
        self.recent.push(Kept {
            items,
            picture,
            _counted: counted,
        });
        let past = self.recent.len().saturating_sub(RECENT);
        self.recent.drain(..past);
    }
}

fn key_of(cursor: CursorId, generation: u64, scale: Scale120) -> RasterKey {
    RasterKey {
        cursor,
        generation,
        scale,
    }
}

/// The declared images `items` name, shared with a job off the loop.
fn images_of<T>(items: &[Item], images: &ImageStore<T>) -> Vec<SharedImage> {
    let mut shared: Vec<SharedImage> = Vec::new();
    for item in items {
        let key = match &item.paint {
            Paint::Image(key) => key.as_slice(),
            Paint::Fill(koke_ui::Fill::Image(fill)) => fill.image_key.as_slice(),
            _ => continue,
        };
        let Some(key) = ImageKey::from_wire(key) else {
            continue;
        };
        if shared.iter().any(|image| image.key() == key) {
            continue;
        }
        shared.extend(images.shared(&key));
    }
    shared
}

#[cfg(test)]
mod tests;
