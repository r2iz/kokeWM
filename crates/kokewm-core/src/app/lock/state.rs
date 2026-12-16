// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the session lock stands (m2-plan 3.7, 4.6), as a pure state machine over the
//! outputs `O` and the lock objects `L` of the clients.
//!
//! From the moment a client asks to lock, the desktop is hidden. The client is told it
//! locked only once every output that was lit at its request has shown the lock (its lock
//! surface or the cover) or has gone dark or away: an output that is not lit shows nothing
//! the lock must hide, and shows the lock before anything else once it lights up again.
//! A lock whose client goes without unlocking abandons the session to the cover: it stays
//! locked, and a new client may take the lock over.

use std::collections::BTreeSet;

/// Where the session lock stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum LockState<O, L> {
    #[default]
    Unlocked,
    /// `lock` asked to lock: the desktop is hidden, and `waiting` are the outputs that have
    /// not shown the lock yet.
    Locking { lock: L, waiting: BTreeSet<O> },
    /// `lock` was told it locked; it alone unlocks.
    Locked { lock: L },
    /// The lock's client went without unlocking: the cover shows until a new lock unlocks.
    Abandoned,
}

/// The answer to a request to lock.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum LockRequest {
    /// Another client holds the lock: the request is refused (`finished`).
    Refused,
    /// The lock waits for the lit outputs to show it.
    Waiting,
    /// No output had to show it: the lock holds at once (`locked`).
    Locked,
}

impl<O: Ord, L: PartialEq> LockState<O, L> {
    /// `lock` asks to lock the session while `lit` are the lit outputs. Refused while
    /// another lock is held; an abandoned session is taken over.
    pub(crate) fn request(&mut self, lock: L, lit: impl IntoIterator<Item = O>) -> LockRequest {
        match self {
            Self::Locking { .. } | Self::Locked { .. } => LockRequest::Refused,
            Self::Unlocked | Self::Abandoned => {
                let waiting: BTreeSet<O> = lit.into_iter().collect();
                if waiting.is_empty() {
                    *self = Self::Locked { lock };
                    LockRequest::Locked
                } else {
                    *self = Self::Locking { lock, waiting };
                    LockRequest::Waiting
                }
            }
        }
    }

    /// Output `output` shows the lock now, or no longer needs to (it went dark or away).
    /// True if the lock holds now: its client is to be told.
    pub(crate) fn covered(&mut self, output: &O) -> bool {
        let Self::Locking { waiting, .. } = self else {
            return false;
        };
        if !waiting.remove(output) || !waiting.is_empty() {
            return false;
        }
        let Self::Locking { lock, .. } = std::mem::take(self) else {
            unreachable!("matched above");
        };
        *self = Self::Locked { lock };
        true
    }

    /// `lock`, which holds, unlocks the session. False if `lock` does not hold it.
    pub(crate) fn unlock(&mut self, lock: &L) -> bool {
        if !matches!(self, Self::Locked { lock: held } if held == lock) {
            return false;
        }
        *self = Self::Unlocked;
        true
    }

    /// `lock` went without unlocking (its client died, or gave the lock up before it
    /// held): the session stays locked. False if `lock` was not the session's.
    pub(crate) fn abandon(&mut self, lock: &L) -> bool {
        if self.lock() != Some(lock) {
            return false;
        }
        *self = Self::Abandoned;
        true
    }

    /// The lock of the client that locks or locked the session.
    pub(crate) fn lock(&self) -> Option<&L> {
        match self {
            Self::Locking { lock, .. } | Self::Locked { lock } => Some(lock),
            Self::Unlocked | Self::Abandoned => None,
        }
    }

    /// Whether the desktop is hidden: from the request to lock until the unlock.
    pub(crate) fn hides_desktop(&self) -> bool {
        !matches!(self, Self::Unlocked)
    }
}

#[cfg(test)]
mod tests {
    use super::{LockRequest, LockState};

    type State = LockState<u32, &'static str>;

    fn waiting(state: &State) -> Vec<u32> {
        match state {
            LockState::Locking { waiting, .. } => waiting.iter().copied().collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn the_lock_holds_once_every_lit_output_showed_it() {
        let mut state = State::default();
        assert!(!state.hides_desktop());

        assert_eq!(state.request("a", [1, 2]), LockRequest::Waiting);
        assert!(state.hides_desktop(), "hidden from the request on");
        assert_eq!(waiting(&state), [1, 2]);

        assert!(!state.covered(&1));
        assert!(!state.covered(&1), "once per output");
        assert!(!state.covered(&7), "an output it does not wait for");
        assert_eq!(waiting(&state), [2]);

        assert!(state.covered(&2), "the last one: locked now");
        assert_eq!(state, LockState::Locked { lock: "a" });
        assert!(!state.covered(&2), "told once");
    }

    #[test]
    fn without_a_lit_output_the_lock_holds_at_once() {
        let mut state = State::default();
        assert_eq!(state.request("a", []), LockRequest::Locked);
        assert_eq!(state, LockState::Locked { lock: "a" });
    }

    #[test]
    fn a_second_lock_is_refused_while_one_is_held() {
        let mut state = State::default();
        assert_eq!(state.request("a", [1]), LockRequest::Waiting);
        assert_eq!(state.request("b", [1]), LockRequest::Refused);
        assert!(state.covered(&1));
        assert_eq!(state.request("b", []), LockRequest::Refused);
        assert_eq!(state.lock(), Some(&"a"));
    }

    #[test]
    fn only_the_lock_that_holds_unlocks() {
        let mut state = State::default();
        state.request("a", [1]);
        assert!(!state.unlock(&"a"), "not before it holds");
        assert!(state.covered(&1));
        assert!(!state.unlock(&"b"));
        assert!(state.unlock(&"a"));
        assert_eq!(state, LockState::Unlocked);
        assert!(!state.hides_desktop());
    }

    #[test]
    fn a_lock_that_goes_abandons_the_session_to_the_cover() {
        for covered in [false, true] {
            let mut state = State::default();
            state.request("a", [1]);
            if covered {
                assert!(state.covered(&1));
            }
            assert!(!state.abandon(&"b"), "not the session's lock");

            assert!(state.abandon(&"a"));

            assert_eq!(state, LockState::Abandoned);
            assert!(state.hides_desktop(), "still locked");
            assert_eq!(state.lock(), None);
            assert!(!state.unlock(&"a"));
        }
    }

    #[test]
    fn a_new_lock_takes_an_abandoned_session_over() {
        let mut state = State::default();
        state.request("a", []);
        state.abandon(&"a");

        assert_eq!(state.request("b", [3]), LockRequest::Waiting);
        assert_eq!(waiting(&state), [3]);
        assert!(state.covered(&3));
        assert!(state.unlock(&"b"));
        assert_eq!(state, LockState::Unlocked);
    }

    #[test]
    fn nothing_is_waited_for_unless_locking() {
        let mut state = State::default();
        assert!(!state.covered(&1));
        assert_eq!(state, LockState::Unlocked);
        state.request("a", [1, 2]);
        state.abandon(&"a");
        assert!(!state.covered(&1));
        assert_eq!(state, LockState::Abandoned);
    }
}
