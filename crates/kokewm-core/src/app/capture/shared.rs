// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows that wear their decoration's Captured look (judgment-log 144.5): a window does
//! once one of its shares (a window cast of it, an image-copy session of it that is not a
//! cursor's) has lived [`ON_AFTER`], and until [`OFF_AFTER`] after its last share ended. A
//! short share (a picker's preview, a one-shot capture) never turns it on, and a share started
//! again within the hold never turns it off.
//!
//! A window's shares count from their own starts: the oldest live one decides when the look
//! turns on. A hold counts from the first follow that saw the window's last share gone; a share
//! that started once the hold had run out waits its own second. The tracking is of one mapping
//! of a window: one that maps again starts afresh ([`SharedWindows::forget`]).

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;

use crate::wm::WindowId;

/// How long a share of a window lives before the window wears the look.
pub(super) const ON_AFTER: Duration = Duration::from_secs(1);

/// How long a window keeps the look after its last share ended.
pub(super) const OFF_AFTER: Duration = Duration::from_secs(3);

/// Which windows wear the look, and the turns to come.
#[derive(Debug, Default)]
pub(super) struct SharedWindows {
    /// The windows that wear it: `None` while shared, else since when no share was seen.
    wearing: BTreeMap<WindowId, Option<MonoTime>>,
    /// The shared windows that do not wear it yet, by their oldest live share's start.
    waiting: BTreeMap<WindowId, MonoTime>,
}

impl SharedWindows {
    /// Whether no window is wearing or waiting to wear the Captured look.
    pub(super) fn is_empty(&self) -> bool {
        self.wearing.is_empty() && self.waiting.is_empty()
    }

    /// Follows the shares live at `now` (each a window with its share's start): the windows
    /// whose look turns on (true) or off (false), in window order. Times that do not go
    /// forward are taken as they come.
    pub(super) fn follow(
        &mut self,
        now: MonoTime,
        shares: impl IntoIterator<Item = (WindowId, MonoTime)>,
    ) -> Vec<(WindowId, bool)> {
        let mut oldest: BTreeMap<WindowId, MonoTime> = BTreeMap::new();
        for (window, start) in shares {
            oldest
                .entry(window)
                .and_modify(|t| *t = (*t).min(start))
                .or_insert(start);
        }
        let mut turned = Vec::new();
        self.waiting.clear();
        for (&window, &start) in &oldest {
            let old_enough = now.saturating_duration_since(start) >= ON_AFTER;
            match self.wearing.get(&window) {
                // The hold ran out before this share started: the look went off then.
                Some(Some(gone)) if start.saturating_duration_since(*gone) >= OFF_AFTER => {
                    if old_enough {
                        // Off and on again since the last follow: no turn.
                        self.wearing.insert(window, None);
                    } else {
                        self.wearing.remove(&window);
                        turned.push((window, false));
                        self.waiting.insert(window, start);
                    }
                }
                Some(_) => {
                    self.wearing.insert(window, None);
                }
                None if old_enough => {
                    self.wearing.insert(window, None);
                    turned.push((window, true));
                }
                None => {
                    self.waiting.insert(window, start);
                }
            }
        }
        self.wearing.retain(|window, gone| {
            if oldest.contains_key(window) {
                return true;
            }
            let since = *gone.get_or_insert(now);
            let kept = now.saturating_duration_since(since) < OFF_AFTER;
            if !kept {
                turned.push((*window, false));
            }
            kept
        });
        turned.sort_unstable();
        turned
    }

    /// When it changes next without a share starting or ending: a waiting window's turn on,
    /// a held one's turn off (none past the clock's range: that turn never comes).
    pub(super) fn deadline(&self) -> Option<MonoTime> {
        let on = self
            .waiting
            .values()
            .filter_map(|start| start.checked_add(ON_AFTER));
        let off = self
            .wearing
            .values()
            .flatten()
            .filter_map(|gone| gone.checked_add(OFF_AFTER));
        on.chain(off).min()
    }

    /// How many windows wear the look.
    pub(super) fn wearing(&self) -> usize {
        self.wearing.len()
    }

    /// `window`'s mapping ended: a later share of it counts afresh.
    pub(super) fn forget(&mut self, window: WindowId) {
        self.wearing.remove(&window);
        self.waiting.remove(&window);
    }
}
