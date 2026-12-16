// SPDX-License-Identifier: GPL-3.0-or-later
//! The content cache of an output's glasses (m6-plan 4.12's CP-M6-1 note (2); the user's
//! answer J-3649: reuse the previous blur while nothing behind the glass changed).
//!
//! A glass's blur is reused only when its key is the one it was computed under (the cache's
//! table, which a device rebuild replaces; the caller's context: the output's transform and
//! scale and the drawing order under the glass; the glass's region; its filter, the seed of
//! its grain included) **and** nothing under it changed where it reads: no damage the
//! caller reports below it, and no glass below it blurred anew in the same frame (whose
//! content then changed). Damage alone does not decide: a glass that moves over a still
//! wallpaper has no damage under its new read region, but its key changed.
//!
//! A frame that draws a glass's earlier blur without asking for it again (the damage lay
//! above the glass alone) counts it as reused and drawn, once a frame (CP-M6-3 G4-6).
//!
//! A glass that its caller does not let blur anew in a frame (kokewm-core's glasses past the
//! output's blur area, judgment-log 134) draws its kept blur instead: the blur computed under
//! the same key whose backdrop still draws, whatever changed under the glass
//! ([`GlassCache::kept`]). A glass whose kept blur is drawn after something under it changed,
//! or that has none to draw, is stale (marked each time, [`GlassCache::mark_stale`]) until it
//! is blurred anew or forgotten, and its blur is not reused meanwhile: the next frame that
//! lets it blur blurs it anew. The mark of a stale glass that keeps no blur here goes once the
//! caller's latest frame did not make it ([`GlassCache::retain_stale`]; judgment-log 145): it
//! guards nothing then, and the glass, made again, is marked again. A kept blur drawn counts
//! as kept, not as reused, once a frame.

use std::collections::BTreeMap;

use koke_geom::{Framebuffer, Rect};

use super::BackdropKey;
use crate::ops::{BlurFilter, Glass, GlassId};

/// How often an output's glasses were blurred and reused
/// ([`Backdrops::glass_stats`](crate::Backdrops::glass_stats)).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GlassStats {
    /// The blurs computed: each a capture run through the filter.
    pub runs: u64,
    /// The frames that drew a glass's previous blur instead.
    pub reuses: u64,
    /// The batches the computed blurs were run in (each a run of the chain's passes;
    /// m6-plan 4.12's CP-M6-1 note (1): the fixed cost of a capture is per batch).
    pub batches: u64,
    /// The frames that drew a glass's kept blur in place of a capture, whatever changed
    /// under it ([`FrameRecorder::glass_kept`](crate::FrameRecorder::glass_kept));
    /// `reuses` does not count them.
    pub kept: u64,
}

/// One glass's last blur.
#[derive(Clone, Debug)]
struct Cached {
    key: BackdropKey,
    context: u64,
    region: Rect<i32, Framebuffer>,
    filter: BlurFilter,
    /// What it read.
    read: Rect<i32, Framebuffer>,
    /// The frame that computed it.
    computed: u64,
    /// The frame that last drew it.
    used: u64,
    /// The frame that last served it as a kept blur ([`GlassCache::kept_served`]).
    served: Option<u64>,
}

impl Cached {
    /// Whether it was computed under `glass`'s key, reading `read`.
    fn is_of(&self, glass: &Glass, read: Rect<i32, Framebuffer>) -> bool {
        self.context == glass.context
            && self.region == glass.region
            && self.filter == glass.filter
            && self.read == read
    }
}

/// The glasses of one output's backdrops, by id.
#[derive(Debug, Default)]
pub(crate) struct GlassCache {
    entries: BTreeMap<GlassId, Cached>,
    /// The stale glasses, with how often each was marked since it was last blurred anew;
    /// apart from the entries, so that a glass with no kept blur is listed too.
    stale: BTreeMap<GlassId, u64>,
    stats: GlassStats,
}

impl GlassCache {
    /// The most glasses kept; past it the least recently drawn one goes. Every glass piece
    /// of the output's windows keeps its blur, those its caller does not let blur anew for
    /// drawing it (judgment-log 134, J-10044).
    pub(crate) const MAX: usize = 256;

    /// The blur of `glass` to draw again in frame `frame`, if one applies: same key, its
    /// backdrop still draws (`draws`), the glass is not stale, none of `below` (what changed
    /// under the glass since it was computed) meets `read` (what a new blur would read), and
    /// no other glass blurred anew in this frame lies within `read`.
    pub(crate) fn reusable(
        &self,
        glass: &Glass,
        read: Rect<i32, Framebuffer>,
        below: &[Rect<i32, Framebuffer>],
        frame: u64,
        draws: impl Fn(&BackdropKey) -> bool,
    ) -> Option<BackdropKey> {
        if self.stale.contains_key(&glass.id) {
            return None;
        }
        let cached = self.entries.get(&glass.id)?;
        let meets =
            |r: &Rect<i32, Framebuffer>| r.intersection(&read).is_some_and(|i| !i.is_empty());
        let changed_below = below.iter().any(meets)
            || self.entries.iter().any(|(id, other)| {
                *id != glass.id && other.computed == frame && meets(&other.region)
            });
        (cached.is_of(glass, read) && !changed_below && draws(&cached.key))
            .then(|| cached.key.clone())
    }

    /// The kept blur of `glass` to draw in place of a capture, whatever changed under it:
    /// the blur computed under its key, reading `read`, whose backdrop still draws (`draws`).
    /// Neither what changed below, a glass blurred anew under it, nor staleness counts.
    pub(crate) fn kept(
        &self,
        glass: &Glass,
        read: Rect<i32, Framebuffer>,
        draws: impl Fn(&BackdropKey) -> bool,
    ) -> Option<BackdropKey> {
        let cached = self.entries.get(&glass.id)?;
        (cached.is_of(glass, read) && draws(&cached.key)).then(|| cached.key.clone())
    }

    /// `glass`'s kept blur is served in frame `frame`: drawn in that frame, it counts as kept
    /// ([`GlassCache::drawn`]).
    pub(crate) fn kept_served(&mut self, glass: GlassId, frame: u64) {
        if let Some(cached) = self.entries.get_mut(&glass) {
            cached.served = Some(frame);
        }
    }

    /// Marks `glass` stale once more: its kept blur is drawn after something under it
    /// changed, or it has none to draw.
    pub(crate) fn mark_stale(&mut self, glass: GlassId) {
        *self.stale.entry(glass).or_default() += 1;
    }

    /// The stale glasses, with how often each was marked since it was last blurred anew.
    pub(crate) fn stale(&self) -> impl Iterator<Item = (GlassId, u64)> {
        self.stale.iter().map(|(id, marks)| (*id, *marks))
    }

    /// `glass`'s previous blur is drawn in frame `frame`.
    pub(crate) fn reused(&mut self, glass: GlassId, frame: u64) {
        if let Some(cached) = self.entries.get_mut(&glass) {
            cached.used = frame;
            self.stats.reuses += 1;
        }
    }

    /// The glass whose blur is the backdrop of `key` is drawn in frame `frame` (it was
    /// computed or reused in an earlier one, or served as kept): drawn as recent, and counted
    /// unless this frame counted it already: as kept if this frame served it as kept, else
    /// as a reuse.
    pub(crate) fn drawn(&mut self, key: &BackdropKey, frame: u64) {
        if let Some(cached) = self
            .entries
            .values_mut()
            .find(|c| c.key == *key && c.used != frame)
        {
            cached.used = frame;
            if cached.served == Some(frame) {
                self.stats.kept += 1;
            } else {
                self.stats.reuses += 1;
            }
        }
    }

    /// `glass` was blurred anew in frame `frame` into the backdrop of `key`, reading `read`:
    /// it is no longer stale.
    pub(crate) fn computed(
        &mut self,
        glass: &Glass,
        read: Rect<i32, Framebuffer>,
        key: BackdropKey,
        frame: u64,
    ) {
        self.stats.runs += 1;
        self.stale.remove(&glass.id);
        self.entries.insert(
            glass.id,
            Cached {
                key,
                context: glass.context,
                region: glass.region,
                filter: glass.filter,
                read,
                computed: frame,
                used: frame,
                served: None,
            },
        );
        while self.entries.len() > Self::MAX {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, c)| c.used)
                .map(|(id, _)| *id)
                .expect("an entry");
            self.entries.remove(&oldest);
        }
    }

    /// Forgets the least recently drawn glass whose backdrop nothing but the cache holds (no
    /// display list, no drawn element), so that its image goes with the table's next retire
    /// (the blur budget, m6-plan 4.11); false if there is none.
    pub(crate) fn forget_unheld(&mut self) -> bool {
        let oldest = self
            .entries
            .iter()
            .filter(|(_, c)| c.key.is_unshared())
            .min_by_key(|(_, c)| c.used)
            .map(|(id, _)| *id);
        oldest.is_some_and(|id| self.entries.remove(&id).is_some())
    }

    /// A new batch of blurs was opened.
    pub(crate) fn batch_opened(&mut self) {
        self.stats.batches += 1;
    }

    /// Keeps the stale marks of the glasses it keeps a blur of and of those `made` names;
    /// forgets the others'.
    pub(crate) fn retain_stale(&mut self, made: impl Fn(GlassId) -> bool) {
        let entries = &self.entries;
        self.stale
            .retain(|id, _| entries.contains_key(id) || made(*id));
    }

    /// Forgets `glass`: its next frame blurs anew, its backdrop goes once nothing else holds
    /// its key, and it is no longer stale.
    pub(crate) fn forget(&mut self, glass: GlassId) {
        self.entries.remove(&glass);
        self.stale.remove(&glass);
    }

    /// The counts so far.
    pub(crate) fn stats(&self) -> GlassStats {
        self.stats
    }
}
