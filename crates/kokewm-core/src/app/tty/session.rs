// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat session as the TTY mode sees it: whether it is active, when a failed activation
//! is retried, and when the census taken at a pause is compared after the resume. Pure.
//!
//! A failed activation is retried (by resetting the device) 100 ms, 200 ms and 400 ms
//! later; after the third failed retry the session gives up. The census taken at a pause
//! is compared two seconds after the first flip that follows the resume, once the redraw
//! of the resume is on screen and what the pause left behind has been retired. A pause
//! cancels whatever is due.

use std::time::Duration;

use koke_resource::census::CensusSnapshot;
use koke_time::MonoTime;

/// The delays before each retry of a failed activation.
const ACTIVATION_RETRIES: [Duration; 3] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
];
/// How long after the first flip of a resume the census is compared.
const CENSUS_DELAY: Duration = Duration::from_secs(2);

/// What the session's timer is due for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SessionDue {
    /// Retry the failed activation.
    RetryActivation,
    /// Compare the census with this one, taken at the latest pause.
    CompareCensus(CensusSnapshot),
}

/// The seat session of the TTY mode. It starts active.
#[derive(Debug)]
pub(crate) struct TtySession {
    active: bool,
    pauses: u32,
    resumes: u32,
    failed_activations: usize,
    census_at_pause: Option<CensusSnapshot>,
    /// A resume waits for its first flip before the census is compared.
    awaiting_first_flip: bool,
    due: Option<(MonoTime, SessionDue)>,
}

impl TtySession {
    /// An active session (the seat was waited for before the start).
    pub(crate) fn new() -> Self {
        Self {
            active: true,
            pauses: 0,
            resumes: 0,
            failed_activations: 0,
            census_at_pause: None,
            awaiting_first_flip: false,
            due: None,
        }
    }

    /// Whether the device may be used: the latest activation succeeded, and no pause
    /// followed.
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Whether the device is activated by a reset (`KmsSession::reset`): an activation
    /// failed since the latest pause, and none succeeded since. Smithay keeps a device whose
    /// activation failed marked active, and activating it again would skip its reset.
    pub(crate) fn activates_by_reset(&self) -> bool {
        self.failed_activations > 0
    }

    /// The resumes so far: the number of the latest one, 0 before the first.
    pub(crate) fn resumes(&self) -> u32 {
        self.resumes
    }

    /// The session was paused while `census` was counted; what was due is cancelled.
    /// Returns the pause's number (1 for the first).
    pub(crate) fn paused(&mut self, census: CensusSnapshot) -> u32 {
        self.active = false;
        self.pauses = self.pauses.saturating_add(1);
        self.failed_activations = 0;
        self.census_at_pause = Some(census);
        self.awaiting_first_flip = false;
        self.due = None;
        self.pauses
    }

    /// Activating the device (or resetting it on a retry) succeeded. Returns the resume's
    /// number (1 for the first).
    pub(crate) fn activated(&mut self) -> u32 {
        self.active = true;
        self.resumes = self.resumes.saturating_add(1);
        self.failed_activations = 0;
        self.awaiting_first_flip = self.census_at_pause.is_some();
        self.due = None;
        self.resumes
    }

    /// Activating the device (or resetting it on a retry) failed at `now`: when to retry,
    /// or `None` once the retries are spent.
    pub(crate) fn activation_failed(&mut self, now: MonoTime) -> Option<MonoTime> {
        let retry = ACTIVATION_RETRIES
            .get(self.failed_activations)
            .and_then(|&delay| now.checked_add(delay));
        self.failed_activations = self.failed_activations.saturating_add(1);
        self.due = retry.map(|at| (at, SessionDue::RetryActivation));
        retry
    }

    /// A flip completed at `now`: the first one after a resume schedules the census
    /// comparison.
    pub(crate) fn flipped(&mut self, now: MonoTime) {
        if !self.active || !self.awaiting_first_flip {
            return;
        }
        self.awaiting_first_flip = false;
        self.due = match (now.checked_add(CENSUS_DELAY), self.census_at_pause.clone()) {
            (Some(at), Some(census)) => Some((at, SessionDue::CompareCensus(census))),
            _ => None,
        };
    }

    /// When the session's timer is due, if anything is.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.due.as_ref().map(|&(at, _)| at)
    }

    /// The timer fired at `now`: what is due, if anything (once).
    pub(crate) fn on_timer(&mut self, now: MonoTime) -> Option<SessionDue> {
        if self.deadline()? > now {
            return None;
        }
        self.due.take().map(|(_, due)| due)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_resource::census::{Census, CensusKey};
    use koke_time::MonoTime;

    use super::{SessionDue, TtySession};

    const THING: CensusKey = CensusKey::new("test.thing");

    fn ms(n: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(n))
    }

    fn census_of(count: usize) -> koke_resource::census::CensusSnapshot {
        let census = Census::default();
        let tracked: Vec<_> = (0..count).map(|_| census.track(THING)).collect();
        let snapshot = census.snapshot();
        drop(tracked);
        snapshot
    }

    #[test]
    fn it_starts_active_and_a_pause_and_an_activation_are_numbered() {
        let mut session = TtySession::new();
        assert!(session.is_active());

        assert_eq!(session.paused(census_of(0)), 1);
        assert!(!session.is_active());
        assert_eq!(session.activated(), 1);
        assert!(session.is_active());
        assert_eq!(session.paused(census_of(0)), 2);
        assert_eq!(session.resumes(), 1, "the latest resume");
        assert_eq!(session.activated(), 2);
        assert_eq!(session.resumes(), 2);
    }

    #[test]
    fn a_failed_activation_is_retried_after_100_200_and_400_ms_then_given_up() {
        let mut session = TtySession::new();
        session.paused(census_of(0));

        assert_eq!(session.activation_failed(ms(1000)), Some(ms(1100)));
        assert_eq!(session.deadline(), Some(ms(1100)));
        assert_eq!(session.on_timer(ms(1099)), None, "not due yet");
        assert_eq!(
            session.on_timer(ms(1100)),
            Some(SessionDue::RetryActivation)
        );
        assert_eq!(session.on_timer(ms(1100)), None, "a retry is due once");
        assert_eq!(session.activation_failed(ms(1100)), Some(ms(1300)));
        assert_eq!(
            session.on_timer(ms(1300)),
            Some(SessionDue::RetryActivation)
        );
        assert_eq!(session.activation_failed(ms(1300)), Some(ms(1700)));
        assert_eq!(
            session.on_timer(ms(1700)),
            Some(SessionDue::RetryActivation)
        );

        assert_eq!(session.activation_failed(ms(1700)), None, "given up");
        assert_eq!(session.deadline(), None);
        assert!(!session.is_active());
    }

    /// Each pause starts the retries afresh, and an activation that succeeds ends them.
    #[test]
    fn a_pause_or_a_success_resets_the_retries() {
        let mut session = TtySession::new();
        session.paused(census_of(0));
        session.activation_failed(ms(0));
        session.on_timer(ms(100));
        session.activation_failed(ms(100));

        session.paused(census_of(0));
        assert_eq!(session.deadline(), None, "the pause cancels the retry");
        assert_eq!(
            session.activation_failed(ms(500)),
            Some(ms(600)),
            "the first retry again"
        );
        session.on_timer(ms(600));
        session.activated();
        assert_eq!(session.deadline(), None);

        session.paused(census_of(0));
        assert_eq!(session.activation_failed(ms(900)), Some(ms(1000)));
    }

    /// From a failed activation until the next pause or success, the device is activated
    /// by a reset, also once the retries are spent.
    #[test]
    fn a_failed_activation_makes_every_later_one_a_reset_until_a_pause_or_a_success() {
        let mut session = TtySession::new();
        assert!(!session.activates_by_reset());
        session.paused(census_of(0));
        assert!(!session.activates_by_reset());

        session.activation_failed(ms(0));
        assert!(session.activates_by_reset());
        session.activated();
        assert!(!session.activates_by_reset(), "a success");

        session.paused(census_of(0));
        session.activation_failed(ms(0));
        session.paused(census_of(0));
        assert!(!session.activates_by_reset(), "a pause");

        for t in 0..4 {
            session.activation_failed(ms(t));
        }
        assert_eq!(session.deadline(), None, "given up");
        assert!(session.activates_by_reset());
    }

    #[test]
    fn the_census_is_compared_2_s_after_the_first_flip_of_a_resume() {
        let mut session = TtySession::new();
        session.flipped(ms(10));
        assert_eq!(session.deadline(), None, "the start is no resume");

        let at_pause = census_of(3);
        session.paused(at_pause.clone());
        session.flipped(ms(20));
        assert_eq!(session.deadline(), None, "a flip while paused");
        session.activated();
        assert_eq!(session.deadline(), None, "it waits for the first flip");
        session.flipped(ms(100));
        assert_eq!(session.deadline(), Some(ms(2100)));
        session.flipped(ms(116));
        assert_eq!(
            session.deadline(),
            Some(ms(2100)),
            "only the first flip counts"
        );

        assert_eq!(session.on_timer(ms(2099)), None);
        assert_eq!(
            session.on_timer(ms(2100)),
            Some(SessionDue::CompareCensus(at_pause))
        );
        assert_eq!(session.on_timer(ms(4000)), None, "once");
        session.flipped(ms(4000));
        assert_eq!(session.deadline(), None, "until the next resume");
    }

    #[test]
    fn a_pause_cancels_the_census_comparison() {
        let mut session = TtySession::new();
        session.paused(census_of(1));
        session.activated();
        session.flipped(ms(0));
        assert!(session.deadline().is_some());

        let second = census_of(2);
        session.paused(second.clone());
        assert_eq!(session.deadline(), None);
        assert_eq!(session.on_timer(ms(2000)), None);
        session.activated();
        session.flipped(ms(3000));
        assert_eq!(
            session.on_timer(ms(5000)),
            Some(SessionDue::CompareCensus(second)),
            "the census of the latest pause"
        );
    }
}
