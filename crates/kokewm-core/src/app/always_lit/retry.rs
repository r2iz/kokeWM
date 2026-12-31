// SPDX-License-Identifier: GPL-3.0-or-later
//! When the heads KMS refused are asked again. An input asks for that, and inputs come by the
//! thousand: the heads are left alone for [`BETWEEN_TRIES`] after a refusal, and what was asked
//! meanwhile is owed, and done then without another input. Whatever may let KMS take what it
//! refused counts at once.

use std::time::Duration;

use koke_time::MonoTime;

use crate::app::profiles::Resort;

/// How long the heads KMS refused are left alone.
const BETWEEN_TRIES: Duration = Duration::from_secs(1);

/// What became of the heads KMS refused, and what is owed them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Retry {
    /// Something changed since the last try that KMS may go by.
    pub(super) is_new: bool,
    /// The user was active since.
    pub(super) is_called: bool,
    /// They are to be asked again once they may be.
    pub(super) is_owed: bool,
    pub(super) refused_at: Option<MonoTime>,
    /// What was tried since something changed or the user was active: the last resorts KMS
    /// refused, and none of them for the heads as they are wanted, waited for in vain.
    pub(super) tried: Vec<Option<Resort>>,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            is_new: true,
            is_called: false,
            is_owed: false,
            refused_at: None,
            tried: Vec::new(),
        }
    }
}

impl Retry {
    /// KMS may take by now what it refused: other heads are connected or wanted, the session or
    /// the machine is back, a CRTC is free, or someone asks for light in so many words.
    pub(crate) fn anew(&mut self) {
        *self = Self::default();
    }

    /// The user is active.
    pub(crate) fn called(&mut self) {
        self.is_called = true;
    }

    /// KMS refused a head at `now`, or to light it.
    pub(crate) fn refused(&mut self, now: MonoTime) {
        self.refused_at = Some(now);
    }

    /// What kept heads off for now is over (`app::tty::fd_retry`). The light was left to that.
    pub(crate) fn waited(&mut self) {
        self.is_owed = true;
    }

    /// It was not over by `now`, long after: the light is to come from elsewhere.
    pub(crate) fn waited_in_vain(&mut self, now: MonoTime) {
        self.refused(now);
        self.is_owed = true;
        self.tried.push(None);
    }

    /// Whether heads may be waited for: not again, once they were in vain.
    pub(crate) fn may_wait(&self) -> bool {
        !self.tried.contains(&None)
    }

    /// As much time passes as they are left alone.
    #[cfg(test)]
    pub(crate) fn wait(&mut self) {
        let earlier = |at: MonoTime| at.since_origin().saturating_sub(BETWEEN_TRIES);
        let refused = self.refused_at.map(earlier);
        self.refused_at = refused.map(MonoTime::from_since_origin);
    }

    /// Whether the heads it refused may be asked again at `now`.
    pub(super) fn may_ask(&self, now: MonoTime) -> bool {
        let refused = self.refused_at;
        refused.is_none_or(|at| now.saturating_duration_since(at) >= BETWEEN_TRIES)
    }

    /// When they are to be asked again, if that is owed them.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        let refused = self.refused_at.filter(|_| self.is_owed);
        refused?.checked_add(BETWEEN_TRIES)
    }
}
