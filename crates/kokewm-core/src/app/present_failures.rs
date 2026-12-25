// SPDX-License-Identifier: GPL-3.0-or-later
//! When failed presents end a TTY session (judgment-log 135, F7): after more than
//! [`MAX_OTHER_FAILURES`] in a row, as since M1 (J-214); but a present that failed because
//! kokeWM is out of fds (EMFILE or ENFILE: `PresentError::out_of_fds`) does not count to
//! them, nor does one that found the GPU busy with the frames before it: the GPU makes room as
//! it goes on, and one that hangs ends the session by the flip it does not finish, or by the
//! device it loses. One KMS was too busy for while it had leased a part of itself out (ADR-044)
//! does not count either: that ends the session once it went on as long as a flip may take.
//! The frames the session has no other for (a color switch's, a head's first) wait for the same
//! two ([`was_busy`]), each kind for a time of its own (`tty::hdr`, `tty::fd_retry`).
//! Failures for want of fds end the session only once they went on for more than
//! [`OUT_OF_FDS_FOR`] with no present between: the time for the fds clients hold to be let
//! go (a leaking client's end, the fd pressure's shed, a client ended for fds it sent at the
//! limit). The other failures within such a run still count. The run is the frame clock's:
//! a present that did not fail, a pause or a resume starts it over. A run's first failure for
//! want of fds is told (a WARN with what holds the fds), at most once per [`OUT_OF_FDS_FOR`]
//! whatever the runs: at the edge of the limit presents fail and succeed in turn
//! (judgment-log 135.7).

use std::time::Duration;

use koke_time::MonoTime;

use crate::output::PresentError;
use crate::vk_smithay::frame::is_gpu_busy;

/// Failed presents of other causes in a row a session survives.
pub(crate) const MAX_OTHER_FAILURES: u32 = 8;
/// How long presents may fail for want of fds before the session ends.
pub(crate) const OUT_OF_FDS_FOR: Duration = Duration::from_secs(60);

/// The failures of a run of failed presents, and when the want of fds was last told.
#[derive(Debug, Default)]
pub(crate) struct FailureRun {
    /// The failures of other causes.
    others: u32,
    /// When the run's first failure for want of fds was.
    out_of_fds_since: Option<MonoTime>,
    /// When a failure for want of fds was last told, in this run or an earlier one.
    told_at: Option<MonoTime>,
    /// When the run's first [`Cause::BusyWithLease`] was.
    busy_since: Option<MonoTime>,
}

/// Whether a present failed with `error` only because the GPU ([`Cause::GpuBusy`]) or KMS
/// ([`Cause::BusyWithLease`]: a part of the device is `leased`) was busy. That passes: a frame
/// the session has no other for (a color switch's, a head's first) waits for it.
pub(crate) fn was_busy(error: &PresentError, leased: bool) -> bool {
    is_gpu_busy(error) || (leased && error.kms_busy())
}

/// Why a present failed, as far as the session's end goes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    /// kokeWM, or the system, is out of fds.
    OutOfFds,
    /// The GPU had no room for another submission (`vk_smithay::frame::is_gpu_busy`).
    GpuBusy,
    /// KMS was busy (`PresentError::kms_busy`) while a part of the device is leased: a modeset
    /// of the lessee's may take in the desktop's CRTCs, which take flips again once it is
    /// done. `lost`: how long that may go on, which is as long as a flip may be pending.
    BusyWithLease {
        lost: Duration,
    },
    Other,
}

/// What a failed present means for the session.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// It goes on (the frame is retried). `tell_out_of_fds` on the run's first failure for
    /// want of fds if none was told in the last [`OUT_OF_FDS_FOR`]: the one that is told.
    Retry { tell_out_of_fds: bool },
    /// More than [`MAX_OTHER_FAILURES`] of other causes failed in the run, or KMS stayed busy
    /// with a lease for too long.
    StopFailing,
    /// Presents have failed for want of fds for more than [`OUT_OF_FDS_FOR`].
    StopOutOfFds,
}

impl FailureRun {
    /// A present failed at `now` for `cause`. `in_a_row` is the frame clock's count of failed
    /// presents in a row, this one included: at 1 a run starts.
    pub(crate) fn failed(&mut self, cause: Cause, in_a_row: u32, now: MonoTime) -> Verdict {
        if in_a_row <= 1 {
            *self = Self {
                told_at: self.told_at,
                ..Self::default()
            };
        }
        let retry = Verdict::Retry {
            tell_out_of_fds: false,
        };
        match cause {
            Cause::OutOfFds => {}
            Cause::GpuBusy => return retry,
            Cause::BusyWithLease { lost } => {
                let since = *self.busy_since.get_or_insert(now);
                return if now.saturating_duration_since(since) >= lost {
                    Verdict::StopFailing
                } else {
                    retry
                };
            }
            Cause::Other => {
                self.others = self.others.saturating_add(1);
                return if self.others > MAX_OTHER_FAILURES {
                    Verdict::StopFailing
                } else {
                    retry
                };
            }
        }
        match self.out_of_fds_since {
            None => {
                self.out_of_fds_since = Some(now);
                let tell = self
                    .told_at
                    .is_none_or(|at| now.saturating_duration_since(at) >= OUT_OF_FDS_FOR);
                if tell {
                    self.told_at = Some(now);
                }
                Verdict::Retry {
                    tell_out_of_fds: tell,
                }
            }
            Some(since) if now.saturating_duration_since(since) > OUT_OF_FDS_FOR => {
                Verdict::StopOutOfFds
            }
            Some(_) => retry,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::{Cause, FailureRun, Verdict};

    const RETRY: Verdict = Verdict::Retry {
        tell_out_of_fds: false,
    };
    const TELL_OUT_OF_FDS: Verdict = Verdict::Retry {
        tell_out_of_fds: true,
    };

    fn at(secs: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_secs(1_000 + secs))
    }

    /// The failures of one run: `(cause, second)` each, counted in a row from 1.
    fn run(failures: &[(Cause, u64)]) -> Vec<Verdict> {
        let mut run = FailureRun::default();
        (1..)
            .zip(failures)
            .map(|(in_a_row, &(cause, second))| run.failed(cause, in_a_row, at(second)))
            .collect()
    }

    /// J-10122: failures for want of fds do not end the session within a minute: twenty a
    /// second apart go on, and only the first is told.
    #[test]
    fn failures_for_want_of_fds_go_on_and_are_told_once() {
        let failures: Vec<(Cause, u64)> = (0..20).map(|second| (Cause::OutOfFds, second)).collect();

        let verdicts = run(&failures);

        assert_eq!(verdicts[0], TELL_OUT_OF_FDS);
        assert!(verdicts[1..].iter().all(|&v| v == RETRY), "{verdicts:?}");
    }

    /// J-10122: they end the session once they went on for more than 60 s.
    #[test]
    fn failures_for_want_of_fds_end_the_session_past_a_minute() {
        let failures: Vec<(Cause, u64)> =
            (0..=61).map(|second| (Cause::OutOfFds, second)).collect();

        let verdicts = run(&failures);

        assert!(
            verdicts[1..=60].iter().all(|&v| v == RETRY),
            "up to 60 s: {verdicts:?}"
        );
        assert_eq!(verdicts[61], Verdict::StopOutOfFds, "61 s after the first");
    }

    /// J-214's rule stays for the other failures: the ninth in a row ends the session.
    #[test]
    fn nine_other_failures_end_the_session() {
        let failures: Vec<(Cause, u64)> = (0..9).map(|second| (Cause::Other, second)).collect();

        let verdicts = run(&failures);

        assert!(verdicts[..8].iter().all(|&v| v == RETRY), "{verdicts:?}");
        assert_eq!(verdicts[8], Verdict::StopFailing);
    }

    /// J-10122: within a run for want of fds the other failures still count to eight.
    #[test]
    fn other_failures_within_a_run_for_want_of_fds_still_count() {
        let mut failures: Vec<(Cause, u64)> =
            (0..5).map(|second| (Cause::OutOfFds, second)).collect();
        failures.extend((5..13).map(|second| (Cause::Other, second)));
        failures.push((Cause::OutOfFds, 13));
        failures.push((Cause::Other, 14));

        let verdicts = run(&failures);

        assert_eq!(verdicts[0], TELL_OUT_OF_FDS);
        assert!(verdicts[1..14].iter().all(|&v| v == RETRY), "{verdicts:?}");
        assert_eq!(verdicts[14], Verdict::StopFailing, "the ninth other");
    }

    /// ADR-044: a lessee's modeset that keeps KMS busy is waited for as long as a flip is,
    /// however often a present is refused meanwhile, and no longer.
    #[test]
    fn kms_busy_with_a_lease_ends_the_session_when_a_flip_would_be_lost() {
        let busy = Cause::BusyWithLease {
            lost: Duration::from_secs(12),
        };
        let mut failures: Vec<(Cause, u64)> = vec![(busy, 0); 20];
        failures.extend((1..=12).map(|second| (busy, second)));

        let verdicts = run(&failures);

        assert!(verdicts[..31].iter().all(|&v| v == RETRY), "{verdicts:?}");
        assert_eq!(verdicts[31], Verdict::StopFailing, "12 s after the first");
    }

    /// The other failures within such a run still count, and a present starts it over.
    #[test]
    fn a_run_busy_with_a_lease_counts_the_other_failures_and_starts_over() {
        let busy = Cause::BusyWithLease {
            lost: Duration::from_secs(12),
        };
        let mut failures = vec![(busy, 0)];
        failures.extend((1..=9).map(|second| (Cause::Other, second)));
        let verdicts = run(&failures);
        assert!(verdicts[..9].iter().all(|&v| v == RETRY), "{verdicts:?}");
        assert_eq!(verdicts[9], Verdict::StopFailing, "the ninth other");

        let mut run = FailureRun::default();
        assert_eq!(run.failed(busy, 1, at(0)), RETRY);
        assert_eq!(run.failed(busy, 1, at(100)), RETRY, "a new run");
        assert_eq!(run.failed(busy, 2, at(111)), RETRY);
        assert_eq!(run.failed(busy, 3, at(112)), Verdict::StopFailing);
    }

    /// ADR-041: a present that finds every submit slot in flight is tried again for as long as
    /// that lasts, and does not count to the other failures of its run.
    #[test]
    fn a_busy_gpu_does_not_end_the_session() {
        let mut failures: Vec<(Cause, u64)> = (0..8).map(|second| (Cause::Other, second)).collect();
        failures.extend((8..100).map(|second| (Cause::GpuBusy, second)));
        failures.push((Cause::Other, 100));

        let verdicts = run(&failures);

        assert!(verdicts[..100].iter().all(|&v| v == RETRY), "{verdicts:?}");
        assert_eq!(verdicts[100], Verdict::StopFailing, "the ninth other");
    }

    /// judgment-log 135.7: at the edge of the limit presents fail and succeed in turn, and
    /// each failure starts a run; the WARN of a run's first failure for want of fds is told
    /// at most once a minute, whatever the runs.
    #[test]
    fn the_want_of_fds_is_told_at_most_once_a_minute() {
        let mut run = FailureRun::default();

        assert_eq!(run.failed(Cause::OutOfFds, 1, at(0)), TELL_OUT_OF_FDS);
        for second in 1..60 {
            assert_eq!(
                run.failed(Cause::OutOfFds, 1, at(second)),
                RETRY,
                "{second} s: a new run"
            );
        }
        assert_eq!(
            run.failed(Cause::OutOfFds, 1, at(60)),
            TELL_OUT_OF_FDS,
            "a minute later"
        );
        assert_eq!(run.failed(Cause::OutOfFds, 2, at(61)), RETRY);
    }

    /// A present that did not fail (the frame clock's count starts over) starts the run over.
    #[test]
    fn a_present_starts_the_run_over() {
        let mut run = FailureRun::default();
        for in_a_row in 1..=8 {
            assert_eq!(run.failed(Cause::Other, in_a_row, at(0)), RETRY);
        }
        assert_eq!(run.failed(Cause::OutOfFds, 9, at(1)), TELL_OUT_OF_FDS);

        assert_eq!(run.failed(Cause::Other, 1, at(100)), RETRY, "a new run");
        assert_eq!(
            run.failed(Cause::OutOfFds, 2, at(101)),
            TELL_OUT_OF_FDS,
            "told again"
        );
        for in_a_row in 3..=9 {
            assert_eq!(
                run.failed(Cause::Other, in_a_row, at(102)),
                RETRY,
                "{in_a_row}"
            );
        }
        assert_eq!(run.failed(Cause::Other, 10, at(103)), Verdict::StopFailing);
        assert_eq!(
            run.failed(Cause::OutOfFds, 1, at(500)),
            TELL_OUT_OF_FDS,
            "a new run"
        );
        assert_eq!(
            run.failed(Cause::OutOfFds, 2, at(561)),
            Verdict::StopOutOfFds
        );
    }
}
