// SPDX-License-Identifier: GPL-3.0-or-later
//! A budget of log lines per key over a period: of the lines another program drives (a
//! policy host's messages, one line each), each key (a window) writes at most `lines` a
//! `period`; the rest are held back, counted by their kind, and told in one line later: at
//! the key's first line after its period, or when it goes. A program that floods kokeWM thus
//! cannot flood kokewm.log (J-5088 (1)).

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;

/// The lines of one key held back, by kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Held<C: Ord>(BTreeMap<C, u32>);

impl<C: Ord + Copy> Held<C> {
    /// The lines of `kind` held back.
    pub(crate) fn of(&self, kind: C) -> u32 {
        self.0.get(&kind).copied().unwrap_or(0)
    }
}

/// What to do with one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Verdict<C: Ord> {
    /// The lines of its key held back before it, to tell first; none if none were.
    pub(crate) held: Option<Held<C>>,
    /// Whether to write it.
    pub(crate) write: bool,
}

/// Each key's lines of a period: see the module documentation.
#[derive(Debug)]
pub(crate) struct LineBudget<K, C: Ord> {
    lines: u32,
    period: Duration,
    keys: BTreeMap<K, Spent<C>>,
}

/// A key's period: when it began, the lines written in it, those held back since the last
/// told.
#[derive(Debug)]
struct Spent<C: Ord> {
    since: MonoTime,
    written: u32,
    held: BTreeMap<C, u32>,
}

impl<K: Ord, C: Ord + Copy> LineBudget<K, C> {
    /// At most `lines` lines a key in each `period`.
    pub(crate) fn new(lines: u32, period: Duration) -> Self {
        Self {
            lines,
            period,
            keys: BTreeMap::new(),
        }
    }

    /// A line of `key` of `kind` at `now`.
    pub(crate) fn line(&mut self, key: K, kind: C, now: MonoTime) -> Verdict<C> {
        let spent = self.keys.entry(key).or_insert_with(|| Spent {
            since: now,
            written: 0,
            held: BTreeMap::new(),
        });
        let mut held = None;
        if now.saturating_duration_since(spent.since) >= self.period {
            held = take_held(&mut spent.held);
            spent.since = now;
            spent.written = 0;
        }
        let write = spent.written < self.lines;
        if write {
            spent.written += 1;
        } else {
            *spent.held.entry(kind).or_insert(0) += 1;
        }
        Verdict { held, write }
    }

    /// `key` went: the lines it held back since the last told, if any.
    pub(crate) fn forget(&mut self, key: &K) -> Option<Held<C>> {
        self.keys
            .remove(key)
            .and_then(|mut spent| take_held(&mut spent.held))
    }

    /// Every key went (the program that drives them did): each one's lines held back.
    pub(crate) fn forget_all(&mut self) -> Vec<(K, Held<C>)> {
        std::mem::take(&mut self.keys)
            .into_iter()
            .filter_map(|(key, mut spent)| Some((key, take_held(&mut spent.held)?)))
            .collect()
    }
}

/// The lines `held` counts, none left in it; none if it counted none.
fn take_held<C: Ord>(held: &mut BTreeMap<C, u32>) -> Option<Held<C>> {
    (!held.is_empty()).then(|| Held(std::mem::take(held)))
}

#[cfg(test)]
mod tests;
