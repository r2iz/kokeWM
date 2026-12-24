// SPDX-License-Identifier: GPL-3.0-or-later
//! The session's locker (`[lock]`; ADR-024): when kokeWM starts the program that locks the
//! session, and what logind is told of the lock.
//!
//! kokeWM draws no lock screen: it starts the program of `[lock] command`, an
//! ext-session-lock-v1 client as any other (`app::lock`), when a lock is asked for: by
//! logind's `Lock` signal to the session, before the machine sleeps (`before_sleep`,
//! `app::sleep`) and after an idle time (`after`, `app::idle`). Without a command nothing is
//! started. The runtime starts it at the end of the loop iteration (`runtime::login_session`).
//!
//! Only one locker comes up at a time. An ask starts nothing while a lock client holds the
//! session, or while the locker started last still comes up: it did not lock yet, and it runs
//! or was started less than [`DETACHED`] ago (a locker may go on in a process of its own, as
//! `swaylock -f` does once it locked). A locker that ended without locking, or did not lock
//! within [`COMING_UP`], is a WARN, and the next ask starts another. A session whose lock
//! client went without unlocking is locked with nobody to unlock it, so an ask does start a
//! locker there. Two starts are [`DETACHED`] apart at least: an ask that comes sooner waits.
//!
//! logind's `Unlock` signal unlocks nothing. A session is unlocked by the lock client that
//! authenticated the user, and by nobody else (ext-session-lock-v1 leaves the compositor no
//! other way): any program of the user's may send that signal through logind.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::time::Duration;

use koke_time::MonoTime;
use nix::unistd::Pid;

use super::State;
use crate::config::LockConfig;

/// How long a started locker keeps another from being started, whatever became of it.
const DETACHED: Duration = Duration::from_secs(1);

/// How long a started locker that runs and did not lock yet keeps another from being started.
const COMING_UP: Duration = Duration::from_secs(10);

/// Why the session is to be locked.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum LockReason {
    /// logind's `Lock` signal to the session (`loginctl lock-session`).
    Logind,
    /// The machine is about to sleep (`[lock] before_sleep`).
    Sleep,
    /// The user was idle for `[lock] after`.
    Idle,
}

/// The locker to start, and the one started last.
#[derive(Debug, Default)]
pub(super) struct Locker {
    /// A lock is asked for, and the runtime has yet to see to it.
    asked: Option<LockReason>,
    /// The last start of a locker.
    last: Option<LastStart>,
    /// What logind was told last.
    hinted: Option<bool>,
}

#[derive(Copy, Clone, Debug)]
struct LastStart {
    at: MonoTime,
    /// The locker, while it comes up.
    coming_up: Option<Pid>,
}

impl State {
    /// Asks for the session's lock: the runtime starts the locker at the end of the loop
    /// iteration, if one is needed ([`Self::take_locker`]).
    pub(crate) fn ask_lock(&mut self, reason: LockReason) {
        if self.config().lock.command.is_none() {
            tracing::info!(
                ?reason,
                "a lock is asked for, and [lock] command names no locker"
            );
            return;
        }
        self.locker.asked = Some(reason);
    }

    /// logind's `Unlock` signal: the session stays as it is (see the module documentation).
    pub(crate) fn unlock_asked(&self) {
        tracing::info!(
            locked = self.session_locked(),
            "logind asks the session to unlock: only its lock client unlocks it"
        );
    }

    /// Asks for the lock the machine's sleep comes after, if `[lock]` says so and no lock
    /// client is at it. True if the sleep is to wait for it: the lock screen is not up yet.
    pub(super) fn lock_before_sleep(&mut self) -> bool {
        let lock = &self.config().lock;
        if lock.command.is_none() || !lock.before_sleep || self.lock_presented() {
            return false;
        }
        if !self.lock_held() {
            self.ask_lock(LockReason::Sleep);
        }
        true
    }

    /// The locker to start at `now`, if a lock was asked for and one is needed (the module's
    /// rules; `runs` says whether a program kokeWM started still runs).
    pub(crate) fn take_locker(
        &mut self,
        now: MonoTime,
        runs: impl FnOnce(Pid) -> bool,
    ) -> Option<Vec<String>> {
        self.follow_started_locker(now, runs);
        let reason = self.locker.asked?;
        if self.lock_held() {
            tracing::debug!(?reason, "the session is locked already: no locker starts");
            self.locker.asked = None;
            return None;
        }
        if let Some(last) = self.locker.last {
            if last.coming_up.is_some() {
                tracing::trace!(?reason, "a locker comes up already: no second one starts");
                self.locker.asked = None;
                return None;
            }
            if now.saturating_duration_since(last.at) < DETACHED {
                return None;
            }
        }
        self.locker.asked = None;
        let command = self.config().lock.command.clone()?;
        tracing::info!(?reason, "the session's locker starts");
        Some(command)
    }

    /// Forgets the locker started last once it no longer comes up: a lock client holds the
    /// session, or the locker did not lock it (a WARN).
    fn follow_started_locker(&mut self, now: MonoTime, runs: impl FnOnce(Pid) -> bool) {
        let Some(LastStart {
            at,
            coming_up: Some(pid),
        }) = self.locker.last
        else {
            return;
        };
        if !self.lock_held() {
            let passed = now.saturating_duration_since(at);
            let ended = passed >= DETACHED && !runs(pid);
            if !ended && passed < COMING_UP {
                return;
            }
            tracing::warn!(ended, "the session's locker did not lock the session");
        }
        self.locker.last = Some(LastStart {
            at,
            coming_up: None,
        });
    }

    /// When [`Self::take_locker`] is to look again at the latest, after `now`, at the locker
    /// that comes up or for an ask that waits; in between it does at each iteration, as when
    /// a program ended.
    pub(crate) fn locker_due(&self, now: MonoTime) -> Option<MonoTime> {
        let last = self.locker.last?;
        let limits: &[Duration] = match (last.coming_up, self.locker.asked) {
            (Some(_), _) => &[DETACHED, COMING_UP],
            (None, Some(_)) => &[DETACHED],
            (None, None) => &[],
        };
        limits
            .iter()
            .filter_map(|limit| last.at.checked_add(*limit))
            .find(|due| *due > now)
    }

    /// The locker [`Self::take_locker`] gave runs as `pid` since `now`, or could not be
    /// started (a sleep that waits for it goes on without a lock).
    pub(crate) fn locker_started(&mut self, pid: Option<Pid>, now: MonoTime) {
        self.locker.last = Some(LastStart {
            at: now,
            coming_up: pid,
        });
        if pid.is_none() {
            self.sleep_without_lock(now);
        }
    }

    /// Whether the session is locked, when logind is to be told: the first time, and each
    /// time it changed.
    pub(crate) fn take_locked_hint(&mut self) -> Option<bool> {
        let locked = self.lock_holds()?;
        (self.locker.hinted.replace(locked) != Some(locked)).then_some(locked)
    }

    /// Follows `[lock]` of the configuration, which was `previous`: the idle lock counts by
    /// it (`app::idle`).
    pub(super) fn locker_configured(&mut self, previous: &LockConfig) {
        let lock = self.config().lock.clone();
        if lock != *previous && lock.command.is_none() && lock.after.is_some() {
            tracing::warn!("[lock] after locks nothing without a [lock] command");
        }
        let after = lock.after.filter(|_| lock.command.is_some());
        self.configure_idle_lock(after);
    }
}
