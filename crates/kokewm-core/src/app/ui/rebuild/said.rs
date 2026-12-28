// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window was called while its policy was asked for its tree (ADR-045 decision 5): the
//! policy reads the app id and the title in the world, at any time after the notice it answers.
//!
//! | A tree | is of what the window was called |
//! |---|---|
//! | that answers a notice | from the notice on |
//! | the policy made on its own | from the last notice whose answer the window took, or since its host came after another |
//! | of before all that is kept (the window took the slot, more than [`MAX_NAMES`] names) | then, by any name: [`Names::lost`] |
//!
//! The app id and the title are one name, whole: what the slot reads of them, and how much of a
//! title a notice tells of, says when to ask, not what hides a tree.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::capture::{Names, SharedNames};

/// The most names kept, the one of now among them, and the most notices.
pub(super) const MAX_NAMES: usize = 64;

/// A name the window had, and how many notices had been told as it was last called so.
#[derive(Clone, Debug)]
struct Former {
    names: Arc<Names>,
    until: u64,
}

/// What one window was called, by the notices told of it in one slot, whose places count from 1.
#[derive(Clone, Debug)]
pub(super) struct Said {
    now: Arc<Names>,
    /// Oldest first, each name once.
    former: VecDeque<Former>,
    /// The numbers of the last notices, oldest first.
    notices: VecDeque<u32>,
    told: u64,
    answered: Option<u64>,
    /// Where the names a tree of no notice may be of begin.
    unasked_from: u64,
    /// Where the names kept begin: some of before are not.
    whole_from: u64,
}

impl Said {
    /// Of a window called `now` from now on.
    pub(super) fn new((app_id, title): (&str, &str)) -> Self {
        Self {
            now: Arc::new(Names::new(app_id, title)),
            former: VecDeque::new(),
            notices: VecDeque::new(),
            told: 0,
            answered: None,
            unasked_from: 0,
            whole_from: 1,
        }
    }

    /// The window is called `app_id` and `title` now.
    pub(super) fn is_called(&mut self, (app_id, title): (&str, &str)) {
        if self.now.app_id == app_id && self.now.title == title {
            return;
        }
        let now = Arc::new(Names::new(app_id, title));
        let was = Former {
            names: std::mem::replace(&mut self.now, now),
            until: self.told,
        };
        self.former.retain(|former| former.names != self.now);
        self.former.push_back(was);
        if self.former.len() >= MAX_NAMES
            && let Some(lost) = self.former.pop_front()
        {
            self.whole_from = self.whole_from.max(lost.until + 1);
        }
    }

    /// The policy was told notice `id`.
    pub(super) fn was_told(&mut self, id: u32) {
        self.told += 1;
        if self.notices.len() == MAX_NAMES {
            self.notices.pop_front();
        }
        self.notices.push_back(id);
    }

    /// The place of notice `id`, if it is one of the last ones.
    pub(super) fn place_of(&self, id: u32) -> Option<u64> {
        let back = self.notices.iter().rev().position(|told| *told == id)?;
        Some(self.told - back as u64)
    }

    /// The place of the last notice whose answer the window took.
    pub(super) fn answered(&self) -> Option<u64> {
        self.answered
    }

    /// The window takes a tree the policy made for it, the answer to notice `answers` (`None`: of
    /// its own accord): what it was called as that was made.
    pub(super) fn taken(&mut self, answers: Option<u32>) -> SharedNames {
        let place = answers.and_then(|id| self.place_of(id));
        let from = place.unwrap_or(self.unasked_from);
        if place.is_some() {
            self.answered = place;
            self.unasked_from = from;
            self.former.retain(|former| former.until >= from);
        }
        let kept = self.former.iter().filter(|former| former.until >= from);
        let lost = (from < self.whole_from).then(|| Arc::new(Names::lost()));
        kept.map(|former| Arc::clone(&former.names))
            .chain([Arc::clone(&self.now)])
            .chain(lost)
            .collect()
    }

    /// Another host comes: it reads what the window is called from now on, and is told by notices
    /// of its own.
    pub(super) fn next_host(&mut self) {
        self.former.clear();
        self.notices.clear();
        self.answered = None;
        self.unasked_from = self.told;
        self.whole_from = self.told;
    }

    /// The names other than the window's now that a tree it draws, made `under` these, may be of.
    /// None while the answer to the last notice is to come and can be of no other: it takes the
    /// tree's place.
    pub(super) fn former_in(&self, under: &SharedNames) -> Vec<Arc<Names>> {
        let told_all = self.answered != Some(self.told)
            && self.former.iter().all(|former| former.until < self.told);
        if told_all {
            return Vec::new();
        }
        let former = under.iter().filter(|names| **names != self.now);
        former.cloned().collect()
    }
}

#[cfg(test)]
mod tests;
