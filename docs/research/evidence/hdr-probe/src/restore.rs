// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts the connector's colorimetry back (plan 4, step 9): a blocking ALLOW_MODESET commit
//! of the restore request, retried when interrupted, then every written property read back
//! and logged. `SdrGuard` makes it happen on every way out of the probe: the normal end,
//! any error, signal or paused session (`finish`), and a panic (`Drop`, while unwinding).
//!
//! Once the seat paused the session the fd is no longer the DRM master, and the kernel
//! refuses the commit with EACCES before looking at it (ATOMIC is a DRM_MASTER ioctl), so
//! the attempt cannot race the desktop; the log then says what to do.

use std::time::Duration;

use crate::atomic::{AtomicRequest, CommitFlags, Errno, Value};
use crate::kms::{CommitError, Kms, KmsError};
use crate::log::Log;

/// What the user runs on the VT when the colorimetry was not restored.
pub(crate) const RESTORE_HINT: &str = "scripts/tty-run.sh hdr-restore (hdr-probe --restore-sdr)";

/// How many times the restore commit is tried when the kernel says to try again.
pub(crate) const ATTEMPTS: u32 = 3;
/// The wait between those tries.
pub(crate) const RETRY_AFTER: Duration = Duration::from_millis(100);

/// How the restore went.
#[derive(Debug)]
pub(crate) enum Restored {
    /// Committed, and every property reads back as written.
    Verified { attempts: u32 },
    /// Committed, but these properties read back otherwise: (name, written, read).
    Mismatch(Vec<(String, u64, u64)>),
    /// The kernel refused every attempt.
    Refused(CommitError),
    /// A property could not be read back.
    Unreadable(KmsError),
    /// The kernel refused the commit with EACCES: the fd is not the DRM master any more,
    /// because the seat paused the session.
    SessionLost,
}

impl Restored {
    pub(crate) fn verified(&self) -> bool {
        matches!(self, Restored::Verified { .. })
    }
}

/// Commits `request` (blocking, ALLOW_MODESET) and reads it back, logging each step.
pub(crate) fn restore(kms: &mut impl Kms, request: &AtomicRequest, log: &Log) -> Restored {
    let mut attempts = 0;
    loop {
        attempts += 1;
        match kms.commit(request, CommitFlags::ALLOW_MODESET) {
            Ok(()) => break,
            Err(CommitError::Rejected(errno)) if attempts < ATTEMPTS && retried(errno) => {
                log.line(format_args!(
                    "restore attempt={attempts} refused {errno}; trying again"
                ));
                let _ = kms.pump(RETRY_AFTER);
            }
            Err(CommitError::Rejected(Errno::EACCES)) => {
                log.line(format_args!(
                    "restore REFUSED attempts={attempts}: not the DRM master (the seat paused the session); \
                     the desktop writes Colorspace and HDR_OUTPUT_METADATA on its next commit, \
                     and if the colors stay wrong run {RESTORE_HINT}"
                ));
                return Restored::SessionLost;
            }
            Err(e) => {
                log.line(format_args!(
                    "restore FAILED attempts={attempts}: {e}; the connector may stay in HDR: run {RESTORE_HINT}"
                ));
                return Restored::Refused(e);
            }
        }
    }
    let mut read_back = Vec::new();
    let mut mismatches = Vec::new();
    for write in request.writes() {
        let Value::Raw(written) = write.value else {
            continue;
        };
        match kms.read(write.object, write.property_id) {
            Ok(read) => {
                read_back.push(format!("{}={read}", write.property.replace(' ', "_")));
                if read != written {
                    mismatches.push((write.property.clone(), written, read));
                }
            }
            Err(e) => {
                log.line(format_args!(
                    "restore committed but cannot read {} back: {e}",
                    write.property
                ));
                return Restored::Unreadable(e);
            }
        }
    }
    if mismatches.is_empty() {
        log.line(format_args!(
            "restore ok attempts={attempts} read_back {}",
            read_back.join(" ")
        ));
        Restored::Verified { attempts }
    } else {
        log.line(format_args!(
            "restore MISMATCH attempts={attempts} read_back {} (written, read): {mismatches:?}; run {RESTORE_HINT}",
            read_back.join(" ")
        ));
        Restored::Mismatch(mismatches)
    }
}

/// The refusals a blocking commit may get from an interrupted or busy kernel.
fn retried(errno: Errno) -> bool {
    [Errno::EINTR, Errno::EAGAIN, Errno::EBUSY].contains(&errno)
}

/// Restores `request` when dropped unless `finish` did; see the module documentation.
pub(crate) struct SdrGuard<'a, K: Kms> {
    kms: &'a mut K,
    request: &'a AtomicRequest,
    log: &'a Log,
    done: bool,
}

impl<'a, K: Kms> SdrGuard<'a, K> {
    pub(crate) fn arm(kms: &'a mut K, request: &'a AtomicRequest, log: &'a Log) -> Self {
        Self {
            kms,
            request,
            log,
            done: false,
        }
    }

    /// The device, for the probe's steps while the guard is armed.
    pub(crate) fn kms(&mut self) -> &mut K {
        self.kms
    }

    /// Restores now and says how it went.
    pub(crate) fn finish(mut self) -> Restored {
        self.done = true;
        restore(self.kms, self.request, self.log)
    }
}

impl<K: Kms> Drop for SdrGuard<'_, K> {
    fn drop(&mut self) {
        if !self.done {
            self.log.line("restoring on the way out");
            restore(self.kms, self.request, self.log);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atomic::{Object, Write};
    use crate::testing::{Call, FakeKms, SharedBuf};

    const DP2: Object = Object::Connector(521);

    fn request() -> AtomicRequest {
        let mut r = AtomicRequest::default();
        for (name, id, value) in [
            ("Colorspace", 528, 0),
            ("HDR_OUTPUT_METADATA", 8, 0),
            ("max bpc", 527, 8),
        ] {
            r.set(Write {
                object: DP2,
                property: name.into(),
                property_id: id,
                value: Value::Raw(value),
                meaning: None,
            });
        }
        r
    }

    fn hdr_device() -> FakeKms {
        FakeKms::new(151, &[(DP2, 528, 9), (DP2, 8, 1001), (DP2, 527, 10)])
    }

    fn log() -> (Log, SharedBuf) {
        let buf = SharedBuf::default();
        (Log::new(vec![Box::new(buf.clone())]), buf)
    }

    #[test]
    fn restore_commits_blocking_with_allow_modeset_and_verifies_the_read_back() {
        let (log, text) = log();
        let mut kms = hdr_device();
        let restored = restore(&mut kms, &request(), &log);
        assert!(
            matches!(restored, Restored::Verified { attempts: 1 }),
            "{restored:?}"
        );
        let commits = kms.commits();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].1, CommitFlags::ALLOW_MODESET);
        assert_eq!(
            (kms.value(DP2, 528), kms.value(DP2, 8), kms.value(DP2, 527)),
            (Some(0), Some(0), Some(8))
        );
        assert!(kms.calls.contains(&Call::Read(DP2, 528)));
        assert!(text.text().contains("restore ok"), "{}", text.text());
        assert!(text.text().contains("Colorspace=0"), "{}", text.text());
    }

    #[test]
    fn an_interrupted_restore_is_tried_again() {
        let (log, _) = log();
        let mut kms = hdr_device();
        let mut refusals = vec![Errno::EINTR, Errno::EBUSY];
        kms.answer(move |_, _| refusals.pop().map_or(Ok(()), Err));
        let restored = restore(&mut kms, &request(), &log);
        assert!(
            matches!(restored, Restored::Verified { attempts: 3 }),
            "{restored:?}"
        );
        assert!(kms.calls.contains(&Call::Pump(RETRY_AFTER)));
    }

    #[test]
    fn a_refused_restore_is_not_retried_for_other_errors_and_says_what_to_do() {
        let (log, text) = log();
        let mut kms = hdr_device();
        kms.answer(|_, _| Err(Errno::EINVAL));
        let restored = restore(&mut kms, &request(), &log);
        assert!(
            matches!(
                restored,
                Restored::Refused(CommitError::Rejected(Errno::EINVAL))
            ),
            "{restored:?}"
        );
        assert_eq!(kms.commits().len(), 1);
        assert!(
            text.text().contains(RESTORE_HINT)
                && RESTORE_HINT.contains("scripts/tty-run.sh hdr-restore"),
            "{}",
            text.text()
        );
    }

    #[test]
    fn restore_gives_up_after_the_last_attempt() {
        let (log, _) = log();
        let mut kms = hdr_device();
        kms.answer(|_, _| Err(Errno::EBUSY));
        let restored = restore(&mut kms, &request(), &log);
        assert!(
            matches!(
                restored,
                Restored::Refused(CommitError::Rejected(Errno::EBUSY))
            ),
            "{restored:?}"
        );
        assert_eq!(kms.commits().len(), ATTEMPTS as usize);
    }

    #[test]
    fn a_property_that_reads_back_otherwise_is_a_mismatch() {
        let (log, text) = log();
        let mut kms = hdr_device();
        kms.stick(DP2, 528, 9);
        match restore(&mut kms, &request(), &log) {
            Restored::Mismatch(m) => assert_eq!(m, [("Colorspace".to_owned(), 0, 9)]),
            other => panic!("{other:?}"),
        }
        assert!(text.text().contains("MISMATCH"), "{}", text.text());
    }

    #[test]
    fn the_guard_restores_when_dropped_armed() {
        let (log, text) = log();
        let mut kms = hdr_device();
        let request = request();
        {
            let _guard = SdrGuard::arm(&mut kms, &request, &log);
        }
        assert_eq!(kms.commits().len(), 1);
        assert_eq!(kms.value(DP2, 528), Some(0));
        assert!(
            text.text().contains("restoring on the way out"),
            "{}",
            text.text()
        );
    }

    #[test]
    fn finish_restores_once() {
        let (log, _) = log();
        let mut kms = hdr_device();
        let request = request();
        let restored = SdrGuard::arm(&mut kms, &request, &log).finish();
        assert!(restored.verified());
        assert_eq!(kms.commits().len(), 1);
    }

    #[test]
    fn a_restore_refused_for_want_of_master_is_session_lost_tried_once_and_says_what_to_do() {
        let (log, text) = log();
        let mut kms = hdr_device();
        kms.answer(|_, _| Err(Errno::EACCES));
        let restored = restore(&mut kms, &request(), &log);
        assert!(matches!(restored, Restored::SessionLost), "{restored:?}");
        assert_eq!(kms.commits().len(), 1);
        assert!(
            text.text().contains("not the DRM master") && text.text().contains(RESTORE_HINT),
            "{}",
            text.text()
        );
    }
}
