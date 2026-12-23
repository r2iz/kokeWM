// SPDX-License-Identifier: GPL-3.0-or-later
//! How many images one grant was handed as a file of late, and whether another may follow.
//!
//! Whoever was handed a file keeps its memory for as long as they like, which no longer counts
//! towards [`IMAGES_MOST`]. So a grant gets only so much within any [`WINDOW`]. The total has no
//! limit: a long-lived agent goes on getting files.

use std::collections::VecDeque;
use std::time::Duration;

use koke_time::MonoTime;

use super::{IMAGE_LIFE, IMAGES_MOST};

const WINDOW: Duration = IMAGE_LIFE;
/// The most files within one window.
pub(super) const FD_HANDS_MOST: usize = 64;

#[derive(Debug, Default)]
pub(super) struct Handovers {
    /// When each of the last window was, and its image's bytes; the oldest first.
    recent: VecDeque<(MonoTime, usize)>,
}

impl Handovers {
    /// Whether an image of `bytes` may be handed over at `now`.
    pub(super) fn admit(&mut self, bytes: usize, now: MonoTime) -> bool {
        self.recent
            .retain(|(at, _)| now.saturating_duration_since(*at) < WINDOW);
        let handed: usize = self.recent.iter().map(|(_, bytes)| bytes).sum();
        self.recent.len() < FD_HANDS_MOST && handed + bytes <= IMAGES_MOST
    }

    #[cfg(all(test, feature = "testkit"))]
    pub(super) fn count(&self) -> usize {
        self.recent.len()
    }

    /// An image of `bytes` was handed over at `now`.
    pub(super) fn note(&mut self, bytes: usize, now: MonoTime) {
        self.recent.push_back((now, bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> MonoTime {
        MonoTime::ORIGIN
            .checked_add(Duration::from_millis(ms))
            .unwrap()
    }

    #[test]
    fn the_count_is_of_a_window_that_slides() {
        let mut handovers = Handovers::default();
        for n in 0..FD_HANDS_MOST as u64 {
            assert!(handovers.admit(1, at(n)), "{n}");
            handovers.note(1, at(n));
        }
        assert!(!handovers.admit(1, at(100)));
        assert!(!handovers.admit(1, at(59_999)));
        // The first one alone is a window ago.
        assert!(handovers.admit(1, at(60_000)));
        handovers.note(1, at(60_000));
        assert!(!handovers.admit(1, at(60_000)));
        assert!(handovers.admit(1, at(60_001)));
    }

    #[test]
    fn the_bytes_are_of_the_same_window_and_an_image_that_was_not_handed_costs_nothing() {
        let mut handovers = Handovers::default();
        handovers.note(IMAGES_MOST - 10, at(0));
        assert!(!handovers.admit(11, at(1)));
        assert!(handovers.admit(10, at(1)), "exactly the most");
        assert!(handovers.admit(10, at(1)), "admitting is not handing over");
        handovers.note(10, at(1));
        assert!(!handovers.admit(1, at(59_999)));
        assert!(handovers.admit(IMAGES_MOST - 10, at(60_000)));
        assert!(!handovers.admit(IMAGES_MOST - 9, at(60_000)));
    }
}
