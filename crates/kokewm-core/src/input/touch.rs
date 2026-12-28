// SPDX-License-Identifier: GPL-3.0-or-later
//! What the fingers on a touch screen do (ADR-050): everything a screen tells at once is one
//! [`TouchFrame`].

use super::DeviceId;

pub(crate) mod stand_in;

/// What the fingers on one screen did since its last frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TouchFrame {
    pub(crate) screen: DeviceId,
    /// In the order the screen told them.
    pub(crate) changes: Vec<FingerChange>,
    pub(crate) time_us: u64,
}

/// What one finger did.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct FingerChange {
    /// The screen's number for the finger, while it is down.
    pub(crate) slot: i32,
    pub(crate) action: FingerAction,
}

/// Places are fractions of the screen.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum FingerAction {
    Down([f64; 2]),
    Motion([f64; 2]),
    Up,
    /// The screen takes back that this was a finger (a palm, say).
    Cancel,
}

/// Whether the finger in `slot`, which is down, goes up in `rest`, what is left of a frame. The
/// screen that takes one back takes all back.
pub(crate) fn goes_up(rest: &[FingerChange], slot: i32) -> bool {
    let its = rest
        .iter()
        .find(|change| change.action == FingerAction::Cancel || change.slot == slot);
    its.is_some_and(|change| change.action == FingerAction::Up)
}

impl TouchFrame {
    /// Whether a finger comes down in it.
    pub(crate) fn presses(&self) -> bool {
        (self.changes.iter()).any(|change| matches!(change.action, FingerAction::Down(_)))
    }

    /// Whether the fingers only move on.
    pub(crate) fn only_moves(&self) -> bool {
        (self.changes.iter()).all(|change| matches!(change.action, FingerAction::Motion(_)))
    }

    /// Takes in `next`, the following event, if both only move fingers on the same screen:
    /// whether it did.
    pub(crate) fn absorb(&mut self, next: &Self) -> bool {
        if self.screen != next.screen || !self.only_moves() || !next.only_moves() {
            return false;
        }
        for change in &next.changes {
            match (self.changes.iter_mut()).find(|known| known.slot == change.slot) {
                Some(known) => *known = *change,
                None => self.changes.push(*change),
            }
        }
        self.time_us = next.time_us;
        true
    }
}
