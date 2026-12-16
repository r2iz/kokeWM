// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat session of a TTY run, from kokewm's INFO lines (plan 2.5, 2.6): the pauses, the
//! resumes, the VT switches of a round trip, the census compared after each resume, the
//! frames KMS refused while the session went away, and what was logged while a pause
//! awaited its resume.

use super::kokewm_log::{Level, LogEvent};

/// A resume: an activation of the session after a pause.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Resume {
    /// A flip queued before the pause was still pending at the resume (the presenter's
    /// WARN), so its flip is the first after the resume.
    pub(crate) flip_pending: bool,
    /// How long the activation took, in microseconds: from the seat's (Smithay's DEBUG
    /// line of libseat's enable callback, the first since the pause) to kokewm's line. `None`
    /// without the seat's line (`KOKEWM_LOG` without `smithay::backend::session=debug`).
    pub(crate) activation_us: Option<i64>,
}

/// The session events of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SessionEvents {
    pub(crate) pauses: usize,
    /// The activations that followed a pause.
    pub(crate) resumes: Vec<Resume>,
    /// The activations that followed no pause.
    pub(crate) other_activations: usize,
    /// The VT switches kokewm asked for: its own round trips' or the VT binding's.
    pub(crate) switches: usize,
    /// The `changes=` of each census comparison after a resume (`[]` if nothing changed).
    pub(crate) census_changes: Vec<String>,
    /// The frames KMS refused while the session went away.
    pub(crate) refusals: usize,
    /// Of those, the refusals that no pause followed (before the next activation or the end).
    pub(crate) refusals_without_a_pause: usize,
}

/// The crate whose INFO lines tell the session events.
const KOKEWM: &str = "kokewm_core";
pub(crate) const PAUSED: &str = "session paused";
pub(crate) const ACTIVATED: &str = "session activated";
const SWITCHING: &str = "switching to VT";
/// The VT binding's switch (`app::actions`): the user's round trips in M2's sessions.
const SWITCHING_BY_BINDING: &str = "switching the VT";
const CENSUS: &str = "census after resume";
const REFUSED: &str = "KMS refused a frame while the session goes away";
/// The ERROR once the retries of a failed activation are spent; the session ends.
const GIVING_UP: &str = "activating the KMS device failed; giving up";
/// The presenter's WARN at a resume while a flip is pending (`output::drm`).
const FLIP_PENDING: &str = "a flip queued before the pause is still pending";
/// Smithay's DEBUG line as libseat gives the seat back (`KOKEWM_LOG` with
/// `smithay::backend::session=debug`, as `tty-run.sh` sets it): where an activation starts.
const SEAT: &str = "smithay::backend::session";
const SEAT_ENABLED: &str = "Enable callback called";

/// For each of `events`, whether the session was going away when it was logged: a pause
/// follows it, before the next activation.
fn going_away(events: &[LogEvent<'_>]) -> Vec<bool> {
    let mut pause_ahead = false;
    let mut going_away = vec![false; events.len()];
    for (i, event) in events.iter().enumerate().rev() {
        going_away[i] = pause_ahead;
        if !event.logged_in(KOKEWM) {
            continue;
        }
        if event.says(PAUSED) {
            pause_ahead = true;
        } else if event.says(ACTIVATED) {
            pause_ahead = false;
        }
    }
    going_away
}

/// For each of `events`, whether kokewm's next line at INFO or above after it is a refusal
/// of a frame while the session goes away (a pause follows that refusal before the next
/// activation): the lines logged while that frame was queued, such as Smithay's own WARN,
/// precede it so.
pub(crate) fn before_a_refusal_for_the_session(events: &[LogEvent<'_>]) -> Vec<bool> {
    let going_away = going_away(events);
    let mut refusal_next = false;
    let mut before = vec![false; events.len()];
    for (i, event) in events.iter().enumerate().rev() {
        before[i] = refusal_next;
        if event.logged_in(KOKEWM) && event.level >= Level::Info {
            refusal_next = event.says(REFUSED) && going_away[i];
        }
    }
    before
}

/// For each of `events`, whether it was logged while the session was paused before a
/// resume: a pause precedes it, and kokewm's next session line after it (a pause, an
/// activation, or its giving up on a failed activation) is the activation that ends that
/// pause. The retries of a failed activation are logged so.
pub(crate) fn paused_before_a_resume(events: &[LogEvent<'_>]) -> Vec<bool> {
    let mut paused = false;
    let mut after_a_pause = Vec::with_capacity(events.len());
    for event in events {
        after_a_pause.push(paused);
        if !event.logged_in(KOKEWM) {
            continue;
        }
        if event.says(PAUSED) {
            paused = true;
        } else if event.says(ACTIVATED) {
            paused = false;
        }
    }
    let mut activation_next = false;
    let mut before = vec![false; events.len()];
    for (i, event) in events.iter().enumerate().rev() {
        before[i] = activation_next && after_a_pause[i];
        if !event.logged_in(KOKEWM) {
            continue;
        }
        if event.says(ACTIVATED) {
            activation_next = true;
        } else if event.says(PAUSED) || event.says(GIVING_UP) {
            activation_next = false;
        }
    }
    before
}

/// The session events among `events`.
pub(crate) fn session_events(events: &[LogEvent<'_>]) -> SessionEvents {
    let mut session = SessionEvents::default();
    let mut paused = false;
    let mut flip_pending_at_resume = false;
    // When the seat gave the session back, the first time since the pause.
    let mut enabled_at: Option<i64> = None;
    let going_away = going_away(events);
    for (event, going_away) in events.iter().zip(going_away) {
        if event.logged_in(SEAT) && event.says(SEAT_ENABLED) {
            if paused && enabled_at.is_none() {
                enabled_at = event.micros();
            }
            continue;
        }
        if !event.logged_in(KOKEWM) {
            continue;
        }
        if event.says(PAUSED) {
            session.pauses += 1;
            paused = true;
            flip_pending_at_resume = false;
            enabled_at = None;
        } else if event.says(ACTIVATED) {
            if paused {
                session.resumes.push(Resume {
                    flip_pending: flip_pending_at_resume,
                    activation_us: enabled_at
                        .zip(event.micros())
                        .map(|(enabled, activated)| activated - enabled),
                });
            } else {
                session.other_activations += 1;
            }
            paused = false;
        } else if event.says(FLIP_PENDING) {
            match (paused, session.resumes.last_mut()) {
                (false, Some(resume)) => resume.flip_pending = true,
                _ => flip_pending_at_resume = true,
            }
        } else if event.says(SWITCHING) || event.says(SWITCHING_BY_BINDING) {
            session.switches += 1;
        } else if event.says(CENSUS) {
            session
                .census_changes
                .push(event.field("changes").unwrap_or("").to_owned());
        } else if event.says(REFUSED) {
            session.refusals += 1;
            session.refusals_without_a_pause += usize::from(!going_away);
        }
    }
    session
}

#[cfg(test)]
mod tests {
    use super::{
        Resume, SessionEvents, before_a_refusal_for_the_session, going_away,
        paused_before_a_resume, session_events,
    };
    use crate::tty_report::kokewm_log::events;

    /// The lines of plan 2.6 for a round trip, as `KOKEWM_LOG` debug writes them.
    const ROUND_TRIP: &str = "\
2026-10-01T01:15:00.000000Z  INFO kokewm_core::app::tty: seat active seat=seat0 waited_ms=0
2026-10-01T01:15:20.000000Z  INFO kokewm_core::app::tty: switching to VT vt=2 n=1
2026-10-01T01:15:20.001000Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
2026-10-01T01:15:20.002000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:25.000000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-01T01:15:27.100000Z  INFO kokewm_core::app::tty: census after resume n=1 changes=[]
2026-10-01T01:15:45.000000Z  INFO kokewm_core::app::tty: switching to VT vt=2 n=2
2026-10-01T01:15:45.001000Z  INFO kokewm_core::app::tty: session paused n=2
2026-10-01T01:15:50.000000Z  WARN kokewm_core::output::drm: a flip queued before the pause \
is still pending point=812
2026-10-01T01:15:50.000100Z  INFO kokewm_core::app::tty: session activated n=2
2026-10-01T01:15:52.100000Z  INFO kokewm_core::app::tty: census after resume n=2 \
changes=[\"surfaces 3 -> 4\"]
";

    #[test]
    fn a_round_trip_is_read_from_the_session_lines() {
        assert_eq!(
            session_events(&events(ROUND_TRIP)),
            SessionEvents {
                pauses: 2,
                resumes: vec![
                    Resume {
                        flip_pending: false,
                        activation_us: None,
                    },
                    Resume {
                        flip_pending: true,
                        activation_us: None,
                    }
                ],
                other_activations: 0,
                switches: 2,
                census_changes: vec!["[]".to_owned(), "[\"surfaces 3 -> 4\"]".to_owned()],
                refusals: 1,
                refusals_without_a_pause: 0,
            }
        );
        assert_eq!(session_events(&[]), SessionEvents::default());
    }

    /// The presenter's WARN belongs to the resume of the pause it follows, whether it is
    /// logged before the activation's line or after it.
    #[test]
    fn a_pending_flip_belongs_to_the_resume_after_its_pause() {
        let log = "\
2026-10-01T01:15:20.002000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:25.000000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-01T01:15:25.000100Z  WARN kokewm_core::output::drm: a flip queued before the pause \
is still pending point=9
2026-10-01T01:15:45.001000Z  INFO kokewm_core::app::tty: session paused n=2
2026-10-01T01:15:50.000100Z  INFO kokewm_core::app::tty: session activated n=2
";
        let session = session_events(&events(log));
        assert_eq!(
            session.resumes,
            [
                Resume {
                    flip_pending: true,
                    activation_us: None,
                },
                Resume {
                    flip_pending: false,
                    activation_us: None,
                }
            ]
        );
    }

    /// An activation's time runs from the seat's enable callback, the first since the pause
    /// (a failed activation's retries come after it), to kokewm's line.
    #[test]
    fn each_resume_tells_how_long_its_activation_took() {
        let log = "\
2026-10-01T01:15:20.002000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:24.900000Z DEBUG backend_session{type=\"libseat\"}: \
smithay::backend::session::libseat: Enable callback called
2026-10-01T01:15:25.000000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-01T01:15:45.001000Z  INFO kokewm_core::app::tty: session paused n=2
2026-10-01T01:15:49.000000Z DEBUG backend_session{type=\"libseat\"}: \
smithay::backend::session::libseat: Enable callback called
2026-10-01T01:15:49.010000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error retry_in_ms=100
2026-10-01T01:15:49.300000Z  INFO kokewm_core::app::tty: session activated n=2
2026-10-01T01:15:55.001000Z  INFO kokewm_core::app::tty: session paused n=3
2026-10-01T01:15:58.000000Z  INFO kokewm_core::app::tty: session activated n=3
";
        let activations: Vec<Option<i64>> = session_events(&events(log))
            .resumes
            .iter()
            .map(|r| r.activation_us)
            .collect();
        assert_eq!(activations, [Some(100_000), Some(300_000), None]);
    }

    /// A refusal is expected only while the session goes away: a pause follows it.
    #[test]
    fn refusals_that_no_pause_follows_are_counted() {
        let log = "\
2026-10-01T01:15:00.000000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-01T01:15:01.000000Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
2026-10-01T01:15:02.000000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:03.000000Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
2026-10-01T01:15:04.000000Z  INFO kokewm_core::app::tty: session activated n=2
2026-10-01T01:15:05.000000Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
";
        let session = session_events(&events(log));
        assert_eq!(session.refusals, 3);
        assert_eq!(
            session.refusals_without_a_pause, 2,
            "one while paused, one at the end"
        );
        assert_eq!(session.other_activations, 1);
        assert_eq!(session.resumes.len(), 1);
    }

    /// The session goes away from any line to the pause after it, unless an activation
    /// comes first; kokewm's own session lines alone count.
    #[test]
    fn the_session_is_going_away_before_a_pause_that_no_activation_precedes() {
        let log = "\
2026-10-01T01:15:00.000000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-01T01:15:01.000000Z  WARN smithay::backend::drm::surface::atomic: New screen \
configuration invalid!:
2026-10-01T01:15:02.000000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:03.000000Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
2026-10-01T01:15:04.000000Z  INFO kokewm_core::app::tty: session activated n=2
2026-10-01T01:15:05.000000Z  WARN smithay::backend::drm::surface::atomic: New screen \
configuration invalid!:
2026-10-01T01:15:05.000100Z  INFO smithay::backend::session::libseat: session paused n=2
2026-10-01T01:15:06.000000Z  INFO kokewm_core::app::tty: session activated n=3
2026-10-01T01:15:07.000000Z  INFO kokewm_core::app::tty: session paused n=2
2026-10-01T01:15:08.000000Z  WARN smithay::backend::drm::surface::atomic: New screen \
configuration invalid!:
";
        let expected = [
            true, true, false, false, false, false, false, true, false, false,
        ];
        assert_eq!(
            going_away(&events(log)),
            expected,
            "the pause's own line and a line while paused are followed by an activation, \
             Smithay's session line is no pause, and the last line is followed by nothing"
        );
        assert!(going_away(&[]).is_empty());
    }

    /// A line precedes a refusal for the session when kokewm's next line at INFO or above is
    /// that refusal and a pause follows it before the next activation; lines of other crates
    /// and kokewm's DEBUG lines in between do not count.
    #[test]
    fn a_line_precedes_a_refusal_for_the_session_only_as_kokewms_next_line_before_a_pause() {
        let log = "\
2026-10-01T01:15:00.000000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-01T01:15:01.000000Z  WARN smithay::backend::drm::surface::atomic: New screen \
configuration invalid!:
2026-10-01T01:15:01.000100Z  WARN kokewm_core::app::tty: KMS refused a frame; retrying
2026-10-01T01:15:02.000000Z  WARN smithay::backend::drm::surface::atomic: New screen \
configuration invalid!:
2026-10-01T01:15:02.000100Z  INFO smithay::backend::drm::compositor: a line in between
2026-10-01T01:15:02.000200Z DEBUG kokewm_core::app::runtime: a line in between
2026-10-01T01:15:02.000300Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
2026-10-01T01:15:02.000400Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:03.000000Z  WARN smithay::backend::drm::surface::atomic: New screen \
configuration invalid!:
2026-10-01T01:15:03.000100Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
2026-10-01T01:15:04.000000Z  INFO kokewm_core::app::tty: session activated n=2
2026-10-01T01:15:05.000000Z  WARN smithay::backend::drm::surface::atomic: New screen \
configuration invalid!:
2026-10-01T01:15:05.000100Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away
";
        let expected = [
            false, false, true, true, true, true, false, false, false, false, false, false, false,
        ];
        assert_eq!(
            before_a_refusal_for_the_session(&events(log)),
            expected,
            "a WARN before kokewm's WARN, one before its refusal with other lines in between, \
             one before a refusal while paused, and one before a refusal at the end; a \
             refusal itself is followed by the pause"
        );
        assert!(before_a_refusal_for_the_session(&[]).is_empty());
    }

    /// A line is logged while the session is paused before a resume when a pause precedes
    /// it and kokewm's next session line after it is the activation that ends that pause:
    /// not another pause, not an activation while exiting, not the end of the log (nor
    /// giving up on the activation, see the allowlist's test).
    #[test]
    fn a_line_is_paused_before_a_resume_only_when_the_activation_ends_its_pause() {
        let log = "\
2026-10-01T01:15:00.000000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error retry_in_ms=100
2026-10-01T01:15:00.100000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-01T01:15:01.000000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:02.000000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error retry_in_ms=100
2026-10-01T01:15:02.000100Z  INFO smithay::backend::session::libseat: session paused n=1
2026-10-01T01:15:02.100000Z DEBUG kokewm_core::backend::tty::kms: kms state reset \
after=\"a failed activation\"
2026-10-01T01:15:02.100100Z  INFO kokewm_core::app::tty: session activated n=2
2026-10-01T01:15:03.000000Z  INFO kokewm_core::app::tty: session paused n=2
2026-10-01T01:15:04.000000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error retry_in_ms=100
2026-10-01T01:15:05.000000Z  INFO kokewm_core::app::tty: session paused n=3
2026-10-01T01:15:06.000000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error retry_in_ms=100
2026-10-01T01:15:06.100000Z  INFO kokewm_core::app::tty: session activated while exiting n=3
2026-10-01T01:15:07.000000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error retry_in_ms=100
";
        let expected = [
            false, false, false, true, true, true, false, false, false, false, false, false, false,
        ];
        assert_eq!(
            paused_before_a_resume(&events(log)),
            expected,
            "a WARN before an activation that no pause precedes; a WARN, Smithay's session line \
             and kokewm's DEBUG line before the activation that ends the pause; a WARN before \
             another pause, one before an activation while exiting and one at the end"
        );
        assert!(paused_before_a_resume(&[]).is_empty());
    }

    /// Lines from other crates, or with the same words inside a longer message, are no
    /// session events.
    #[test]
    fn only_kokewms_own_session_lines_count() {
        let log = "\
2026-10-01T01:15:00.000000Z  INFO smithay::backend::session::libseat: session paused n=1
2026-10-01T01:15:01.000000Z  INFO kokewm_core::app::tty: session paused twice n=1
";
        assert_eq!(session_events(&events(log)), SessionEvents::default());
    }
}
