// SPDX-License-Identifier: GPL-3.0-or-later
//! How loud the activations that do nothing are told (judgment-log 148, KM5): at INFO, up to
//! [`TOLD_PER_CLICK`] of them, then one notice that the next ones go to DEBUG, until the
//! user's next click lets the next ones be told at INFO again. There is no timer: a client
//! cannot fill the log without the user clicking. The budget is the seat's, shared by every
//! client: the click the user wants explained gets its lines unless other activations that
//! do nothing used up the eight first.

/// How many activations that do nothing are told at INFO after each click (and before the
/// first).
pub(super) const TOLD_PER_CLICK: u32 = 8;

/// How the next activation that does nothing is told.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Tell {
    /// At INFO.
    Info,
    /// The notice at INFO that the next ones go to DEBUG until the next click; this one goes
    /// to DEBUG too.
    InfoThenQuiet,
    /// At DEBUG.
    Debug,
}

/// The activations that do nothing still told at INFO before the next click.
#[derive(Debug)]
pub(super) struct Told {
    left: u32,
    noticed: bool,
}

impl Default for Told {
    /// Full: the first ones are told at INFO.
    fn default() -> Self {
        Self {
            left: TOLD_PER_CLICK,
            noticed: false,
        }
    }
}

impl Told {
    /// How the next activation that does nothing is told.
    pub(super) fn take(&mut self) -> Tell {
        if self.left > 0 {
            self.left -= 1;
            Tell::Info
        } else if self.noticed {
            Tell::Debug
        } else {
            self.noticed = true;
            Tell::InfoThenQuiet
        }
    }

    /// The user clicked: the next ones are told at INFO again.
    pub(super) fn refill(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{TOLD_PER_CLICK, Tell, Told};

    /// D20 (judgment-log 148): the budget starts full: eight at INFO, then the notice (that
    /// one at DEBUG), then DEBUG until a click refills it.
    #[test]
    fn eight_lines_then_one_notice_then_quiet_until_a_refill() {
        let mut told = Told::default();
        let taken: Vec<Tell> = (0..TOLD_PER_CLICK + 3).map(|_| told.take()).collect();
        let mut expected = vec![Tell::Info; 8];
        expected.extend([Tell::InfoThenQuiet, Tell::Debug, Tell::Debug]);
        assert_eq!(taken, expected);

        told.refill();
        assert_eq!(told.take(), Tell::Info);
    }
}
