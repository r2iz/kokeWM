// SPDX-License-Identifier: GPL-3.0-or-later
//! One output frame's budget of decoration draw operations (m6-plan 4.11; ADR-031 decision
//! 25): every piece of every window's decoration takes one, the front ones first; past it
//! the rest is left out. A share is kept for the emergency frame, which draws from it first
//! and then from the rest, so that it shows (and its moves, closes and resizes hit) however
//! many pieces the decorations in front of it took.

/// What is left of one output frame's draw operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiOps {
    /// Left to any decoration.
    shared: usize,
    /// Left to the emergency frame alone.
    kept: usize,
    /// Pieces left out.
    cut: usize,
}

impl UiOps {
    /// One output frame's draw operations (m6-plan 4.11; inferred).
    pub(crate) const PER_FRAME: usize = 16_384;
    /// The emergency frame's share of them (m6-plan 4.11, CP-M6-0; inferred).
    pub(crate) const EMERGENCY: usize = 64;

    /// `total` operations, `kept` of them for the emergency frame.
    pub(crate) fn new(total: usize, kept: usize) -> Self {
        let kept = kept.min(total);
        Self {
            shared: total - kept,
            kept,
            cut: 0,
        }
    }

    /// One output frame's.
    pub(crate) fn per_frame() -> Self {
        Self::new(Self::PER_FRAME, Self::EMERGENCY)
    }

    /// Takes one operation for a piece (of the emergency frame if `emergency`); `false`: the
    /// piece is left out.
    pub(crate) fn take(&mut self, emergency: bool) -> bool {
        if emergency && self.kept > 0 {
            self.kept -= 1;
            return true;
        }
        if self.shared > 0 {
            self.shared -= 1;
            return true;
        }
        self.cut += 1;
        false
    }

    /// Whether `count` operations can all be taken without cutting any piece.
    pub(crate) fn can_take(&self, count: usize, emergency: bool) -> bool {
        let avail = if emergency {
            self.kept.saturating_add(self.shared)
        } else {
            self.shared
        };
        avail >= count
    }

    /// Takes `count` operations (caller ensured [`Self::can_take`]).
    pub(crate) fn take_many(&mut self, mut count: usize, emergency: bool) {
        if emergency && self.kept > 0 {
            let from_kept = self.kept.min(count);
            self.kept -= from_kept;
            count -= from_kept;
        }
        let from_shared = self.shared.min(count);
        self.shared -= from_shared;
        count -= from_shared;
        self.cut += count;
    }

    /// The pieces left out so far.
    pub(crate) fn cut(&self) -> usize {
        self.cut
    }
}
