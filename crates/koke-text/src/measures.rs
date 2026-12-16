// SPDX-License-Identifier: GPL-3.0-or-later
//! The measures a layout reads, learned from the shapes taken (m6-plan 3 の 26; m7-plan
//! C16-3): by key, and by key without a room (the natural width), under the newest font epoch
//! taken. Bounded like the shape cache: past [`MEASURES`] keys, the oldest learned go first (a
//! key learned again stays where it was first learned).
//!
//! The [`TextWorker`](crate::TextWorker) holds the main loop's; a copy elsewhere (the layout
//! worker's) starts as a clone of them and applies every [`MeasureDiff`] after it, in order:
//! it then measures as the main loop's do. The learnings are counted
//! ([`LearnedMeasures::learnings`]) and a diff tells the count before and after it, so that a
//! copy passes over a diff it holds already and knows one it missed (applying a diff twice
//! or skipping one would make it forget other runs than the main loop's at the bound).

use std::collections::{HashMap, VecDeque};

use crate::fonts::FontEpoch;
use crate::shape::{ShapeKey, ShapeMetrics};
use crate::style::TextStyle;
use crate::worker::Measure;

/// The measures kept.
pub(crate) const MEASURES: usize = 4096;

/// The measures learned from the shapes taken, and the font epoch they are read in (none
/// before any font is loaded: [`FontEpoch::NONE`]).
#[derive(Clone, Debug)]
pub struct LearnedMeasures {
    exact: HashMap<ShapeKey, Measure>,
    natural: HashMap<ShapeKey, Measure>,
    order: VecDeque<ShapeKey>,
    epoch: FontEpoch,
    learnings: u64,
}

/// What one learning changed of [`LearnedMeasures`]: the shapes' metrics in the order taken
/// and the font epoch after it. Applied to a copy that held what the learner held before (the
/// copy's [`learnings`](LearnedMeasures::learnings) is the diff's [`before`](Self::before)),
/// it makes the copy hold what the learner holds after.
#[derive(Clone, Debug, PartialEq)]
pub struct MeasureDiff {
    epoch: FontEpoch,
    learned: Vec<(ShapeKey, ShapeMetrics)>,
    before: u64,
    after: u64,
}

impl Default for LearnedMeasures {
    fn default() -> Self {
        Self {
            exact: HashMap::new(),
            natural: HashMap::new(),
            order: VecDeque::new(),
            epoch: FontEpoch::NONE,
            learnings: 0,
        }
    }
}

impl Default for MeasureDiff {
    fn default() -> Self {
        Self {
            epoch: FontEpoch::NONE,
            learned: Vec::new(),
            before: 0,
            after: 0,
        }
    }
}

impl MeasureDiff {
    /// How many shapes it learned.
    pub fn len(&self) -> usize {
        self.learned.len()
    }

    /// Whether it learned no shape (its epoch may still be newer than a copy's).
    pub fn is_empty(&self) -> bool {
        self.learned.is_empty()
    }

    /// The font epoch the measures are read in after it.
    pub fn epoch(&self) -> FontEpoch {
        self.epoch
    }

    /// Its learner's [`learnings`](LearnedMeasures::learnings) before it.
    pub fn before(&self) -> u64 {
        self.before
    }

    /// Its learner's [`learnings`](LearnedMeasures::learnings) after it: one more than
    /// [`Self::before`], or the same when it changed nothing (no shape, the same font epoch).
    pub fn after(&self) -> u64 {
        self.after
    }
}

impl LearnedMeasures {
    /// Learns `taken`'s shapes, in order, the measures being read in `epoch` from now on;
    /// what changed, for the copies.
    pub(crate) fn learn<'a>(
        &mut self,
        epoch: FontEpoch,
        taken: impl IntoIterator<Item = (&'a ShapeKey, &'a ShapeMetrics)>,
    ) -> MeasureDiff {
        let learned: Vec<(ShapeKey, ShapeMetrics)> = taken
            .into_iter()
            .map(|(key, metrics)| (key.clone(), metrics.clone()))
            .collect();
        let changed = !learned.is_empty() || epoch != self.epoch;
        let diff = MeasureDiff {
            epoch,
            learned,
            before: self.learnings,
            after: self.learnings + u64::from(changed),
        };
        self.apply(&diff);
        diff
    }

    /// Applies `diff`, a learning of a table that held what this one holds (whose
    /// [`learnings`](Self::learnings) is the diff's [`before`](MeasureDiff::before)).
    pub fn apply(&mut self, diff: &MeasureDiff) {
        self.epoch = diff.epoch;
        for (key, metrics) in &diff.learned {
            self.learn_one(key, metrics);
        }
        self.learnings = diff.after;
    }

    fn learn_one(&mut self, key: &ShapeKey, metrics: &ShapeMetrics) {
        let measure = Measure {
            width: metrics.width,
            height: metrics.height,
            baseline: metrics.baseline,
            exact: true,
        };
        if self.exact.insert(key.clone(), measure).is_none() {
            self.order.push_back(key.clone());
        }
        self.natural.insert(
            key.unbounded(),
            Measure {
                width: metrics.natural_width,
                ..measure
            },
        );
        while self.order.len() > MEASURES {
            if let Some(oldest) = self.order.pop_front() {
                self.exact.remove(&oldest);
                self.natural.remove(&oldest.unbounded());
            }
        }
    }

    /// Measures `text` in `style` within `room` (the table of
    /// [`TextWorker::measure`](crate::TextWorker::measure)).
    pub fn measure(&self, text: &str, style: &TextStyle, room: f32) -> Measure {
        let key = ShapeKey::new(text, style, room, self.epoch);
        if let Some(&exact) = self.exact.get(&key) {
            return exact;
        }
        if let Some(&natural) = self.natural.get(&key.unbounded()) {
            return Measure {
                width: if room.is_nan() {
                    0.0
                } else {
                    natural.width.min(room.max(0.0))
                },
                exact: false,
                ..natural
            };
        }
        Measure {
            width: 0.0,
            height: style.line_height(),
            baseline: style.size(),
            exact: false,
        }
    }

    /// The font epoch it reads the measures in.
    pub fn epoch(&self) -> FontEpoch {
        self.epoch
    }

    /// How many learnings that changed it it holds (its own, or the diffs a copy applied).
    pub fn learnings(&self) -> u64 {
        self.learnings
    }

    /// How many shapes' measures it keeps.
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Whether it keeps none.
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}
