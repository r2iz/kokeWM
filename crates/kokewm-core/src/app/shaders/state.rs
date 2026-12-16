// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM knows of each shader key (m7-plan 4.7, CX3-2; freeze table 1.5). Pure.
//!
//! A key the connection declared is known from then on, while it is checked too: the
//! declarations that name it are taken (`UNKNOWN_SHADER` is only for a key never declared
//! on the connection). Checking is asynchronous, so a result is matched by its [`Ticket`]:
//! one for a connection that is gone, or for a key no longer being checked, is dropped.
//! Checked shaders are kept for the session, so that a later connection's declaration of
//! the same key is ready at once; so are the refusals that [`Rejection::kept`] keeps for
//! the session, so that a resend is answered at once with the same refusal.

use std::collections::HashMap;
use std::sync::Arc;

use super::checker::Ticket;
use super::reason::Rejected;
#[cfg(doc)]
use super::reason::Rejection;
use super::recheck::{CheckedShader, Outcome};
use super::source::ShaderKey;

/// The most checked shaders the session keeps (J-7189 as choice (d) settled it: the worker's
/// number; twice a connection's 64).
pub(crate) const MAX_CHECKED: usize = 128;
/// The most bytes of checked words the session keeps (twice a connection's 16 MiB).
pub(crate) const MAX_CHECKED_BYTES: usize = 32 << 20;
/// The most refused keys the session keeps (each holds a log of at most 4 KiB).
pub(crate) const MAX_REFUSED: usize = 1024;

/// A key's state on the connection.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// Never declared on the connection (or refused by the queue's budget).
    Absent,
    /// Declared and being checked: known, drawn with the previous generation's shader or
    /// the fallback.
    Checking,
    /// Checked: its pipeline may be made.
    Ready,
    /// Refused: what names it draws the fallback.
    Rejected,
}

/// What a declaration of a key comes to.
#[derive(Clone, Debug)]
pub(crate) enum Declared {
    /// Check it, answering with this ticket.
    Check(Ticket),
    /// Checked already in this session.
    Ready(Arc<CheckedShader>),
    /// Refused already in this session: send the same refusal again.
    Rejected(Rejected),
    /// Declared on this connection already: nothing changes.
    Known,
}

/// What a check's result comes to.
#[derive(Clone, Debug)]
pub(crate) enum Finished {
    /// For a connection that is gone, or a key not being checked: dropped.
    Stale,
    /// The key is ready.
    Ready(Arc<CheckedShader>),
    /// The key is refused: send it.
    Rejected(Rejected),
}

#[derive(Clone, Debug)]
enum Entry {
    Checking,
    Ready(Arc<CheckedShader>),
    Rejected,
}

/// The keys of the session and of the current connection. The session's caches are bounded
/// ([`MAX_CHECKED`], [`MAX_CHECKED_BYTES`], [`MAX_REFUSED`]): past them the oldest entry the
/// current connection does not declare goes (a later declaration of it is checked again).
#[derive(Debug, Default)]
pub(crate) struct ShaderStates {
    generation: u64,
    declared: HashMap<ShaderKey, Entry>,
    checked: HashMap<ShaderKey, (Arc<CheckedShader>, u64)>,
    refused: HashMap<ShaderKey, (Rejected, u64)>,
    /// Orders the caches' entries, the oldest first.
    stamp: u64,
}

impl ShaderStates {
    /// A new connection: the last one's keys are forgotten (their checks' results become
    /// stale); the session's checked shaders and refusals stay. Returns its generation.
    pub(crate) fn connect(&mut self) -> u64 {
        self.generation += 1;
        self.declared.clear();
        self.generation
    }

    /// The connection declares `key`.
    pub(crate) fn declare(&mut self, key: ShaderKey) -> Declared {
        if self.declared.contains_key(&key) {
            return Declared::Known;
        }
        if let Some((rejected, _)) = self.refused.get(&key) {
            self.declared.insert(key, Entry::Rejected);
            return Declared::Rejected(rejected.clone());
        }
        if let Some((shader, _)) = self.checked.get(&key) {
            let shader = Arc::clone(shader);
            self.declared.insert(key, Entry::Ready(Arc::clone(&shader)));
            return Declared::Ready(shader);
        }
        self.declared.insert(key, Entry::Checking);
        Declared::Check(Ticket {
            generation: self.generation,
            key,
        })
    }

    /// The checker's queue did not take the shader of `ticket`: the key is not known (the
    /// host may send it again), and nothing is remembered.
    pub(crate) fn not_taken(&mut self, ticket: Ticket) {
        if self.is_checking(ticket) {
            self.declared.remove(&ticket.key);
        }
    }

    /// The connection forgot `key` (no declaration names it): its state goes unless it is
    /// being checked; the session's checked shader and remembered refusal of it stay.
    pub(crate) fn forget(&mut self, key: &ShaderKey) {
        if !matches!(self.declared.get(key), Some(Entry::Checking)) {
            self.declared.remove(key);
        }
    }

    /// The result of the check of `ticket`.
    pub(crate) fn finish(&mut self, ticket: Ticket, outcome: Outcome) -> Finished {
        if !self.is_checking(ticket) {
            return Finished::Stale;
        }
        match outcome {
            Outcome::Ready(checked) => {
                let shader = Arc::new(checked);
                self.stamp += 1;
                self.checked
                    .insert(ticket.key, (Arc::clone(&shader), self.stamp));
                self.declared
                    .insert(ticket.key, Entry::Ready(Arc::clone(&shader)));
                self.bound();
                Finished::Ready(shader)
            }
            Outcome::Rejected(rejected) => {
                self.remember(ticket.key, &rejected);
                self.declared.insert(ticket.key, Entry::Rejected);
                Finished::Rejected(rejected)
            }
        }
    }

    /// The state of `key` on the connection.
    pub(crate) fn state(&self, key: &ShaderKey) -> State {
        match self.declared.get(key) {
            None => State::Absent,
            Some(Entry::Checking) => State::Checking,
            Some(Entry::Ready(_)) => State::Ready,
            Some(Entry::Rejected) => State::Rejected,
        }
    }

    /// The checked shader of `key`, if the connection declared it and it is ready.
    pub(crate) fn shader(&self, key: &ShaderKey) -> Option<&Arc<CheckedShader>> {
        match self.declared.get(key) {
            Some(Entry::Ready(shader)) => Some(shader),
            _ => None,
        }
    }

    /// The session's checked shader of `key`, declared on the connection or not.
    pub(crate) fn checked(&self, key: &ShaderKey) -> Option<&Arc<CheckedShader>> {
        self.checked.get(key).map(|(shader, _)| shader)
    }

    /// The session keeps `shader` as the checked shader of `key` (a copy's re-read: J-7227),
    /// unless it refused the key; a later declaration of it is ready at once.
    pub(crate) fn seed(&mut self, key: ShaderKey, shader: Arc<CheckedShader>) {
        if self.refused.contains_key(&key) || self.checked.contains_key(&key) {
            return;
        }
        self.stamp += 1;
        self.checked.insert(key, (shader, self.stamp));
        self.bound();
    }

    /// The refusal the session remembers of `key`, if it does (a peek: nothing is declared;
    /// J-7222 as choice (d) settled it).
    pub(crate) fn remembered(&self, key: &ShaderKey) -> Option<&Rejected> {
        self.refused.get(key).map(|(rejected, _)| rejected)
    }

    /// The ready shader of `key` was refused at pipeline time (the helper's verdict, J-7273):
    /// it is refused from then on, remembered by its rule. Whether it was ready.
    pub(crate) fn refuse_ready(&mut self, key: ShaderKey, rejected: Rejected) -> bool {
        if !matches!(self.declared.get(&key), Some(Entry::Ready(_))) {
            return false;
        }
        self.checked.remove(&key);
        self.remember(key, &rejected);
        self.declared.insert(key, Entry::Rejected);
        true
    }

    /// The session's checked shader of `key`, which no connection declares (a copy's), was
    /// refused at pipeline time: dropped, and the refusal remembered by its rule.
    pub(crate) fn refuse_checked(&mut self, key: ShaderKey, rejected: &Rejected) {
        self.checked.remove(&key);
        self.remember(key, rejected);
    }

    /// Keeps `rejected` for `key` if its rule keeps it for the session.
    fn remember(&mut self, key: ShaderKey, rejected: &Rejected) {
        if rejected.kept().in_session() {
            self.stamp += 1;
            self.refused.insert(key, (rejected.clone(), self.stamp));
            self.bound();
        }
    }

    /// Drops the oldest entries the connection does not declare until the caches are within
    /// their bounds.
    fn bound(&mut self) {
        let declared = &self.declared;
        let oldest = |stamps: &mut dyn Iterator<Item = (&ShaderKey, u64)>| {
            stamps
                .filter(|(key, _)| !declared.contains_key(key))
                .min_by_key(|(_, stamp)| *stamp)
                .map(|(key, _)| *key)
        };
        loop {
            let bytes: usize = self
                .checked
                .values()
                .map(|(s, _)| s.shader.words().len() * 4)
                .sum();
            if self.checked.len() <= MAX_CHECKED && bytes <= MAX_CHECKED_BYTES {
                break;
            }
            match oldest(&mut self.checked.iter().map(|(k, (_, t))| (k, *t))) {
                Some(key) => self.checked.remove(&key),
                None => break,
            };
        }
        while self.refused.len() > MAX_REFUSED {
            match oldest(&mut self.refused.iter().map(|(k, (_, t))| (k, *t))) {
                Some(key) => self.refused.remove(&key),
                None => break,
            };
        }
    }

    #[cfg(test)]
    pub(crate) fn checked_len(&self) -> usize {
        self.checked.len()
    }

    #[cfg(test)]
    pub(crate) fn refused_len(&self) -> usize {
        self.refused.len()
    }

    #[cfg(test)]
    pub(crate) fn declared_len(&self) -> usize {
        self.declared.len()
    }

    fn is_checking(&self, ticket: Ticket) -> bool {
        ticket.generation == self.generation
            && matches!(self.declared.get(&ticket.key), Some(Entry::Checking))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sha2::{Digest as _, Sha256};

    use super::{Declared, Finished, ShaderStates, State};
    use crate::app::shaders::checker::Ticket;
    use crate::app::shaders::child::words_bytes;
    use crate::app::shaders::reason::{Rejected, Rejection};
    use crate::app::shaders::recheck::{CheckedShader, Outcome};
    use crate::app::shaders::source::{ShaderKey, ShaderKind};
    use crate::app::shaders::testdata;
    use koke_render::ValidatedSpirv;

    const KEY: ShaderKey = ShaderKey([7; 32]);

    fn ready() -> Outcome {
        let words = testdata::plain();
        let kind = ShaderKind::WindowPlane;
        let shader =
            ValidatedSpirv::new(words.clone().into(), kind.vertex(), kind.allowance(), true)
                .unwrap();
        Outcome::Ready(CheckedShader {
            shader,
            output_sha256: Sha256::digest(words_bytes(&words)).into(),
        })
    }

    fn refused(reason: Rejection) -> Outcome {
        Outcome::Rejected(Rejected::new(reason, "why"))
    }

    fn ticket(declared: Declared) -> Ticket {
        match declared {
            Declared::Check(ticket) => ticket,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_declared_key_is_known_while_checking_then_ready() {
        let mut states = ShaderStates::default();
        states.connect();
        assert_eq!(states.state(&KEY), State::Absent);
        let ticket = ticket(states.declare(KEY));
        assert_eq!(states.state(&KEY), State::Checking);
        assert!(matches!(states.declare(KEY), Declared::Known));
        assert!(states.shader(&KEY).is_none());
        let Finished::Ready(shader) = states.finish(ticket, ready()) else {
            panic!("ready");
        };
        assert_eq!(states.state(&KEY), State::Ready);
        assert!(Arc::ptr_eq(&shader, states.shader(&KEY).unwrap()));
    }

    #[test]
    fn results_after_a_disconnect_are_dropped() {
        let mut states = ShaderStates::default();
        states.connect();
        let old = ticket(states.declare(KEY));
        states.connect();
        assert_eq!(
            states.state(&KEY),
            State::Absent,
            "the new connection's keys"
        );
        let new = ticket(states.declare(KEY));
        assert!(matches!(
            states.finish(old, refused(Rejection::Loop)),
            Finished::Stale
        ));
        assert_eq!(states.state(&KEY), State::Checking);
        assert!(matches!(states.finish(new, ready()), Finished::Ready(_)));
        assert!(
            matches!(states.finish(new, ready()), Finished::Stale),
            "only once"
        );
    }

    #[test]
    fn checked_shaders_and_session_refusals_outlive_the_connection() {
        let mut states = ShaderStates::default();
        let refused_key = ShaderKey([8; 32]);
        states.connect();
        let t = ticket(states.declare(KEY));
        states.finish(t, ready());
        let t = ticket(states.declare(refused_key));
        match states.finish(t, refused(Rejection::UnrollBudget)) {
            Finished::Rejected(r) => assert_eq!(r.reason, Rejection::UnrollBudget),
            other => panic!("{other:?}"),
        }
        states.connect();
        let Declared::Ready(shader) = states.declare(KEY) else {
            panic!("checked in this session");
        };
        assert!(Arc::ptr_eq(&shader, states.shader(&KEY).unwrap()));
        match states.declare(refused_key) {
            Declared::Rejected(r) => assert_eq!(r.reason, Rejection::UnrollBudget),
            other => panic!("{other:?}"),
        }
        assert_eq!(states.state(&refused_key), State::Rejected);
    }

    #[test]
    fn refusals_not_kept_for_the_session_are_checked_again() {
        let mut states = ShaderStates::default();
        states.connect();
        let t = ticket(states.declare(KEY));
        states.finish(t, refused(Rejection::Quarantined));
        assert_eq!(states.state(&KEY), State::Rejected);
        states.connect();
        assert!(
            matches!(states.declare(KEY), Declared::Check(_)),
            "the trial markers keep it"
        );
    }

    /// J-7188 as choice (d) settled it: the checking child's own failure (its wall
    /// deadline, a broken answer) is told and kept for the connection, and the next
    /// connection checks the key again.
    #[test]
    fn a_childs_own_failure_is_kept_for_the_connection_only() {
        let mut states = ShaderStates::default();
        states.connect();
        let t = ticket(states.declare(KEY));
        let failed = Outcome::Rejected(Rejected::transient(Rejection::UnrollBudget, "late"));
        assert!(matches!(states.finish(t, failed), Finished::Rejected(_)));
        assert_eq!(states.state(&KEY), State::Rejected);
        assert!(states.remembered(&KEY).is_none());
        states.connect();
        assert!(matches!(states.declare(KEY), Declared::Check(_)));
    }

    /// J-7222 as choice (d) settled it: the table can see a remembered refusal before it
    /// counts the connection's store.
    #[test]
    fn a_remembered_refusal_can_be_peeked_without_declaring() {
        let mut states = ShaderStates::default();
        states.connect();
        let t = ticket(states.declare(KEY));
        states.finish(t, refused(Rejection::Loop));
        states.connect();
        assert_eq!(
            states.remembered(&KEY).map(|r| r.reason),
            Some(Rejection::Loop)
        );
        assert_eq!(
            states.state(&KEY),
            State::Absent,
            "peeking declares nothing"
        );
    }

    /// A ready shader whose pipeline is refused (J-7273: the helper's COMPILE_BUDGET or
    /// DRIVER) is refused from then on, kept by its reason's rule.
    #[test]
    fn a_ready_shader_refused_at_pipeline_time_is_rejected_and_kept() {
        let mut states = ShaderStates::default();
        states.connect();
        let t = ticket(states.declare(KEY));
        states.finish(t, ready());
        let refused = Rejected::new(Rejection::Driver, "the helper died");
        assert!(states.refuse_ready(KEY, refused.clone()));
        assert_eq!(states.state(&KEY), State::Rejected);
        assert!(states.shader(&KEY).is_none());
        assert!(!states.refuse_ready(KEY, refused), "once");
        states.connect();
        match states.declare(KEY) {
            Declared::Rejected(r) => assert_eq!(r.reason, Rejection::Driver),
            other => panic!("{other:?}"),
        }
    }

    /// J-7189 as choice (d) settled it: the session's checked shaders and refusals are
    /// bounded; the oldest the connection does not declare go first.
    #[test]
    fn the_sessions_caches_are_bounded_keeping_the_connections_keys() {
        let mut states = ShaderStates::default();
        states.connect();
        let first = ShaderKey([0; 32]);
        let t = ticket(states.declare(first));
        states.finish(t, ready());
        for n in 1..=super::MAX_CHECKED {
            states.connect();
            states.declare(first);
            let mut k = [1; 32];
            k[..8].copy_from_slice(&(n as u64).to_le_bytes());
            let key = ShaderKey(k);
            let t = ticket(states.declare(key));
            states.finish(t, ready());
        }
        assert!(states.checked_len() <= super::MAX_CHECKED);
        assert!(
            matches!(states.declare(first), Declared::Known),
            "the connection's key stays"
        );
        for n in 0..(super::MAX_REFUSED + 8) {
            states.connect();
            let mut k = [9; 32];
            k[..8].copy_from_slice(&(n as u64).to_le_bytes());
            let t = ticket(states.declare(ShaderKey(k)));
            states.finish(t, refused(Rejection::Limit));
        }
        assert!(states.refused_len() <= super::MAX_REFUSED);
    }

    #[test]
    fn a_shader_the_queue_did_not_take_is_not_known_nor_remembered() {
        let mut states = ShaderStates::default();
        states.connect();
        let t = ticket(states.declare(KEY));
        states.not_taken(t);
        assert_eq!(states.state(&KEY), State::Absent);
        assert!(matches!(states.declare(KEY), Declared::Check(_)));
    }
}
