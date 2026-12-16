// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout worker's results that wait for a loop to install them (m7-plan C16-1): a loop
//! installs as many as its share of the UI clock lets it, and the rest wait in the order
//! the next loop takes them: the configured lane's first (a configure's revision waits on
//! it), then a window's the pointer is on (its hover shows), then as they came. A newer
//! result of a key takes an older one's place, and the one it replaced is handed back to be
//! dropped off the loop (`LayoutRunner::discard`), as are a window's results at its end.

use std::collections::VecDeque;

use koke_ui::LayoutDone;

use super::super::layouts::job::BuiltRevision;
use super::super::layouts::{EntityKey, Lane};
use crate::wm::WindowId;

/// The results waiting, as they came.
#[derive(Debug, Default)]
pub(super) struct Installs {
    waiting: VecDeque<Done>,
}

/// A worker's result.
type Done = LayoutDone<EntityKey, BuiltRevision>;

impl Installs {
    /// Takes `results` in, each in place of an older result of its key; the results it let
    /// go (replaced, or older than the one waiting).
    #[must_use]
    pub(super) fn take(&mut self, results: impl IntoIterator<Item = Done>) -> Vec<Done> {
        let mut gone = Vec::new();
        for done in results {
            match self.waiting.iter_mut().find(|w| w.key == done.key) {
                Some(older) if older.revision < done.revision => {
                    gone.push(std::mem::replace(older, done));
                }
                Some(_) => gone.push(done),
                None => self.waiting.push_back(done),
            }
        }
        gone
    }

    /// The result to install next: the configured lane's first, then one of a window
    /// `hovered` says the pointer is on, then the oldest.
    pub(super) fn next(&mut self, hovered: impl Fn(WindowId) -> bool) -> Option<Done> {
        let at = self
            .waiting
            .iter()
            .position(|d| d.key.lane == Lane::Configured)
            .or_else(|| self.waiting.iter().position(|d| hovered(d.key.window)))
            .unwrap_or(0);
        self.waiting.remove(at)
    }

    /// Puts `done`, taken by [`Self::next`] and not installed this loop (it waits for its
    /// estimate), back to be taken first.
    pub(super) fn put_back(&mut self, done: Done) {
        self.waiting.push_front(done);
    }

    /// Whether a result of `window` waits.
    pub(super) fn waits(&self, window: WindowId) -> bool {
        self.waiting.iter().any(|d| d.key.window == window)
    }

    /// Takes `window`'s results out (to be dropped off the loop).
    #[must_use]
    pub(super) fn forget(&mut self, window: WindowId) -> Vec<Done> {
        let mut gone = Vec::new();
        let mut kept = VecDeque::with_capacity(self.waiting.len());
        for done in self.waiting.drain(..) {
            if done.key.window == window {
                gone.push(done);
            } else {
                kept.push_back(done);
            }
        }
        self.waiting = kept;
        gone
    }

    /// Whether none waits.
    pub(super) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

#[cfg(test)]
mod tests;
