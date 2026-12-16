// SPDX-License-Identifier: GPL-3.0-or-later
//! The WARN and ERROR events a TTY run may log (plan 2.6), each for a known reason; every
//! other one is unexpected.

use super::kokewm_log::{Level, LogEvent};
use super::{color, device_loss, heads, output_events, services, session};

/// An expected WARN or ERROR event.
struct Allowed {
    level: Level,
    /// The module that logs it, or a crate or module containing that module.
    module: &'static str,
    message: Message,
    /// The runs that may log it; every run if `None`.
    runs: Option<&'static [&'static str]>,
    /// Where in the session it is expected.
    only: Only,
    /// Why it is expected.
    reason: &'static str,
}

/// The message of an expected event.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Message {
    /// This message, alone or followed by fields.
    Is(&'static str),
    /// A message starting with this text (one that formats its values into the text).
    StartsWith(&'static str),
    /// This message with the field `name` of this value (a string's, without its quotes).
    IsWith {
        text: &'static str,
        field: (&'static str, &'static str),
    },
}

/// Where in the session an expected event is expected.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Only {
    /// Anywhere.
    Anywhere,
    /// As part of a frame KMS refused while the session went away: kokewm's next line at
    /// INFO or above is that refusal, and a pause follows the refusal before the next
    /// activation.
    BeforeARefusalForTheSession,
    /// While the session is paused before a resume: a pause precedes it, and kokewm's next
    /// session line is the activation that ends that pause (not another pause, nor giving
    /// up on the activation).
    PausedBeforeAResume,
    /// Before a designed fallback: kokewm's next line at INFO or above is `message`, logged
    /// in `module`.
    BeforeKokewmsLine {
        module: &'static str,
        message: &'static str,
    },
    /// Before kokewm drove the head it names: that head's next outcome is "head driven",
    /// not a refusal (M2 B4).
    BeforeTheHeadDriven,
    /// Before the head it names is back from a suspend: that head's next wake outcome is
    /// that it is back, not that kokewm gave up on it (M2 O6).
    BeforeTheHeadBack,
}

/// The crate of kokewm's own lines.
const KOKEWM: &str = "kokewm_core";

/// The allowlist of plan 2.6: what the G4a review found Smithay and calloop log in a
/// healthy run, what the CP4 review found Smithay logs for a frame refused while the
/// session goes away, the retry of a failed activation that U2 found, Smithay's WARNs at the
/// designed fallbacks of an HDR switch, hdr-rollback's rollback (M1b), the retry of a
/// refused head with implicit modifiers with Smithay's WARNs of the refusal (M2 B4, O1),
/// the designed ways back from a suspend (M2 O6), the losses s7a-lost and s8-lost inject
/// (m3-plan 7.1, m4-plan 7.1) or the driver reports after S7's GPU hang (7.2), and the policy
/// host given up in s8-policy (m4-plan 7.1).
const ALLOWED: [Allowed; 20] = [
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::device::fd",
        message: Message::Is("Unable to become drm master, assuming unprivileged mode"),
        runs: None,
        only: Only::Anywhere,
        reason: "logind made the fd the DRM master; once at the start",
    },
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::surface::atomic",
        message: Message::Is(
            "Failed to destroy old mode property blob: No such file or directory (os error 2)",
        ),
        runs: None,
        only: Only::Anywhere,
        reason: "a modeset from an off CRTC (the start, each resume): Smithay destroys the blob \
                 id 0 it read for no mode",
    },
    Allowed {
        level: Level::Warn,
        module: "calloop",
        message: Message::Is("Received an event for non-existent source"),
        runs: None,
        only: Only::Anywhere,
        reason: "a source removed in the dispatch that had its event: a timer replaced by \
                 another source's callback, or a fence wait done by a client's exit (CP3)",
    },
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::surface::atomic",
        message: Message::Is("New screen configuration invalid!:"),
        runs: None,
        only: Only::BeforeARefusalForTheSession,
        reason: "KMS refused the TEST_ONLY commit before a modeset because logind had already \
                 dropped the DRM master; kokewm took the frame as refused for the session, and \
                 a pause followed",
    },
    Allowed {
        level: Level::Warn,
        module: "kokewm_core::app::tty",
        message: Message::Is("activating the KMS device failed; retrying"),
        runs: None,
        only: Only::PausedBeforeAResume,
        reason: "activating the KMS device at a resume failed (in U2 KMS refused to disable the \
                 connectors, EACCES) and kokewm retried it by a reset, which succeeded: the \
                 designed retry of stage 4",
    },
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::compositor",
        message: Message::StartsWith("Mode-setting failed with buffer format "),
        runs: None,
        only: Only::BeforeKokewmsLine {
            module: "kokewm_core::output::drm::format",
            message: "KMS refused the scanout buffers; asking again without the clear-color \
                      modifier",
        },
        reason: "KMS refused the TEST_ONLY commit of the new scanout buffers of a switch of \
                 depth, and kokewm asked again without the clear-color modifier (M1b T1)",
    },
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::surface::atomic",
        message: Message::Is("New screen configuration invalid!:"),
        runs: None,
        only: Only::BeforeKokewmsLine {
            module: color::HDR,
            message: color::FULL_STATE_RETRY,
        },
        reason: "KMS refused a switch's first frame on Smithay's modeset path, and kokewm \
                 presented it again: plan 3's retry of a first frame (M1b T3). Not expected in \
                 a session: a switch's first frames, the retries included, are page flips, \
                 which Smithay does not log this for (M1b plan 14.5); the rule is kept, as it \
                 allows the WARN only right before the retry. Not before the rollback, which \
                 fails every run but hdr-rollback, whose refusals are injected before KMS",
    },
    Allowed {
        level: Level::Warn,
        module: color::HDR,
        message: Message::IsWith {
            text: color::STEP_FAILED,
            field: ("step", "first_frame"),
        },
        runs: Some(&["hdr-rollback"]),
        only: Only::Anywhere,
        reason: "in hdr-rollback, --debug-fail-hdr-first-frame refused the second switch's \
                 first frame and its retry before KMS, and kokewm rolled back (M1b T3)",
    },
    Allowed {
        level: Level::Warn,
        module: heads::OUTPUTS,
        message: Message::Is(heads::IMPLICIT_RETRY),
        runs: None,
        only: Only::BeforeTheHeadDriven,
        reason: "KMS refused a head's chain or first frame with the renderer's explicit \
                 modifiers, and kokewm drove it with the implicit one: the designed retry \
                 (m2-plan 3.22)",
    },
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::compositor",
        message: Message::StartsWith("Mode-setting failed with buffer format "),
        runs: None,
        only: Only::BeforeKokewmsLine {
            module: heads::OUTPUTS,
            message: heads::IMPLICIT_RETRY,
        },
        reason: "KMS refused the TEST_ONLY commit of a head's new chain, which kokewm asked \
                 for again with implicit modifiers (m2-plan 3.22)",
    },
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::compositor",
        message: Message::StartsWith("Preferred format "),
        runs: None,
        only: Only::BeforeKokewmsLine {
            module: heads::OUTPUTS,
            message: heads::IMPLICIT_RETRY,
        },
        reason: "no scanout format of a head's new chain passed KMS's TEST_ONLY commit, and \
                 kokewm asked for it again with implicit modifiers (m2-plan 3.22)",
    },
    Allowed {
        level: Level::Warn,
        module: "smithay::backend::drm::surface::atomic",
        message: Message::Is("New screen configuration invalid!:"),
        runs: None,
        only: Only::BeforeKokewmsLine {
            module: heads::OUTPUTS,
            message: heads::IMPLICIT_RETRY,
        },
        reason: "KMS refused a head's first frame, a modeset, and kokewm asked for the head \
                 again with implicit modifiers (m2-plan 3.22)",
    },
    Allowed {
        level: Level::Warn,
        module: "kokewm_core::app::tty",
        message: Message::Is(output_events::NOT_BACK_YET),
        runs: None,
        only: Only::BeforeTheHeadBack,
        reason: "a head was not back when read 3 refreshes after a wake (link-status, the \
                 CRTC's mode), and kokewm drove it again until it was: the designed retry \
                 (m2-plan 3.27, O6)",
    },
    Allowed {
        level: Level::Warn,
        module: "kokewm_core::app::tty",
        message: Message::Is(output_events::FLIP_ABANDONED),
        runs: None,
        only: Only::Anywhere,
        reason: "the flip a head queued before a suspend did not come within 3 refreshes of \
                 the wake, and kokewm gave it up: the designed end of a lost flip (m2-plan \
                 3.27, O6)",
    },
    Allowed {
        level: Level::Warn,
        module: "kokewm_core::app::recovery",
        message: Message::Is(device_loss::GPU_LOST),
        runs: Some(&["s7a-lost", "s7-hang", "s8-lost", "s9-lost", "s11-edges"]),
        only: Only::Anywhere,
        reason: "s7a-lost, s8-lost or s9-lost injected a GPU device loss (kokectl debug \
                 gpu-lost), or the driver reported one after S7's GPU hang, which kokewm \
                 detected and rebuilt its device for (m3-plan 7.1, 7.2, m4-plan 7.1, m5a-plan \
                 7.4, ADR-021)",
    },
    Allowed {
        level: Level::Warn,
        module: services::SERVICES,
        message: Message::Is(services::KEEPS_FAILING),
        runs: Some(&["s8-policy"]),
        only: Only::Anywhere,
        reason: "s8-policy's giveup.sh killed the policy host five times in 20 s, after which \
                 the supervisor stops starting it until a restart is asked for (m4-plan 7.1)",
    },
    // S11 (m6-plan 7.1; m6-s11 2): the give-up of the rows that ask for it, the refused
    // configuration of s11-outputs, the hang of the host.
    Allowed {
        level: Level::Warn,
        module: services::SERVICES,
        message: Message::Is(services::KEEPS_FAILING),
        runs: Some(S11_GIVE_UP),
        only: Only::Anywhere,
        reason: "sh s11.sh giveup killed the policy host five times as it came back, after which \
                 the supervisor stops starting it until a restart is asked for (m6-plan 7.1)",
    },
    Allowed {
        level: Level::Warn,
        module: "kokewm_core::app::policy",
        message: Message::Is("kokeWM gave up on the policy host: its own declarations apply"),
        runs: Some(S11_GIVE_UP),
        only: Only::Anywhere,
        reason: "the give-up sh s11.sh giveup asks for: the default tree applies (m6-plan 7.1)",
    },
    Allowed {
        level: Level::Warn,
        module: "kokewm_core::app::policy",
        message: Message::Is("cutting the policy host"),
        runs: Some(&["s11-glass", "s11-policy"]),
        only: Only::Anywhere,
        reason: "sh s11.sh hang stopped the policy host for 5 s, longer than its ping's limit: \
                 kokeWM cuts it and FloatingPolicy decides (m6-plan 7.1 s11-policy)",
    },
    Allowed {
        level: Level::Warn,
        module: "kokewm_core::app::tty::heads_change",
        message: Message::Is("the heads change was refused; nothing changed"),
        runs: Some(&["s11-outputs"]),
        only: Only::Anywhere,
        reason: "sh s11.sh refused asks DP-2 in HDR a mode above hdr_max_refresh_hz, which \
                 kokeWM refuses whole (m6-plan 7.1 s11-outputs, 4.13)",
    },
];

/// The S11 runs whose user gives the policy host up (sh s11.sh giveup; m6-plan 7.1).
const S11_GIVE_UP: &[&str] = &["s11-workspaces", "s11-decor", "s11-glass", "s11-policy"];

/// The WARN and ERROR events of a run, sorted by the allowlist.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Screened<'e, 'a> {
    /// The events the run may not log, in order.
    pub(crate) unexpected: Vec<&'e LogEvent<'a>>,
    /// How many times the run logged each expected event, with the event and its reason,
    /// for those it logged.
    pub(crate) allowed: Vec<(String, usize)>,
}

/// Sorts the WARN and ERROR events among `events` of the run `run` (its name in
/// `scripts/tty-run.sh`).
pub(crate) fn screen<'e, 'a>(events: &'e [LogEvent<'a>], run: &str) -> Screened<'e, 'a> {
    let wheres: Vec<Vec<bool>> = ALLOWED.iter().map(|a| a.only.holds(events)).collect();
    let mut counts = [0_usize; ALLOWED.len()];
    let mut unexpected = Vec::new();
    for (i, event) in events.iter().enumerate() {
        if event.level < Level::Warn {
            continue;
        }
        match ALLOWED
            .iter()
            .zip(&wheres)
            .position(|(a, holds)| a.allows(event, run) && holds[i])
        {
            Some(entry) => counts[entry] += 1,
            None => unexpected.push(event),
        }
    }
    let allowed = ALLOWED
        .iter()
        .zip(counts)
        .filter(|&(_, n)| n > 0)
        .map(|(a, n)| {
            let what = format!(
                "{} {}: {} ({})",
                a.level,
                a.module,
                a.message.text(),
                a.reason
            );
            (what, n)
        })
        .collect();
    Screened {
        unexpected,
        allowed,
    }
}

impl Allowed {
    /// Whether it allows `event` of the run `run`, wherever in the session it was logged.
    fn allows(&self, event: &LogEvent<'_>, run: &str) -> bool {
        event.level == self.level
            && event.logged_in(self.module)
            && match self.message {
                Message::Is(message) => event.says(message),
                Message::StartsWith(start) => event.text.starts_with(start),
                Message::IsWith {
                    text,
                    field: (name, value),
                } => {
                    event.says(text)
                        && event.field(name).map(|v| v.trim_matches('"')) == Some(value)
                }
            }
            && self.runs.is_none_or(|runs| runs.contains(&run))
    }
}

impl Message {
    fn text(self) -> String {
        match self {
            Self::Is(text) | Self::StartsWith(text) => text.to_owned(),
            Self::IsWith {
                text,
                field: (name, value),
            } => format!("{text} {name}={value}"),
        }
    }
}

impl Only {
    /// For each of `events`, whether it was logged where this says.
    fn holds(self, events: &[LogEvent<'_>]) -> Vec<bool> {
        match self {
            Self::Anywhere => vec![true; events.len()],
            Self::BeforeARefusalForTheSession => session::before_a_refusal_for_the_session(events),
            Self::PausedBeforeAResume => session::paused_before_a_resume(events),
            Self::BeforeKokewmsLine { module, message } => {
                before_kokewms_line(events, module, message)
            }
            Self::BeforeTheHeadDriven => heads::before_the_head_driven(events),
            Self::BeforeTheHeadBack => output_events::before_the_head_back(events),
        }
    }
}

/// For each of `events`, whether kokewm's next line at INFO or above after it is `message`
/// logged in `module`: the lines of other crates and kokewm's DEBUG lines in between do not
/// count.
fn before_kokewms_line(events: &[LogEvent<'_>], module: &str, message: &str) -> Vec<bool> {
    let mut line_next = false;
    let mut before = vec![false; events.len()];
    for (i, event) in events.iter().enumerate().rev() {
        before[i] = line_next;
        if event.logged_in(KOKEWM) && event.level >= Level::Info {
            line_next = event.logged_in(module) && event.says(message);
        }
    }
    before
}

#[cfg(test)]
mod tests {
    use super::screen;
    use crate::artifacts::Artifacts;
    use crate::tty_report::color;
    use crate::tty_report::kokewm_log::events;

    const LOG: &str = "\
2026-10-01T01:15:00.000000Z  INFO kokewm: kokewm starting build=0123-4567-89ab
2026-10-01T01:15:00.100000Z  WARN smithay::backend::drm::device::fd: Unable to become drm \
master, assuming unprivileged mode
2026-10-01T01:15:01.000000Z  WARN drm_atomic_surface{crtc=crtc::Handle(151)}: \
smithay::backend::drm::surface::atomic: Failed to destroy old mode property blob: No such \
file or directory (os error 2)
2026-10-01T01:15:02.000000Z  WARN smithay::backend::drm::surface::atomic: Failed to destroy \
old mode property blob: Invalid argument (os error 22)
2026-10-01T01:15:30.000000Z  WARN calloop::loop_logic: Received an event for non-existent \
source reg_token=RegistrationToken { inner: TokenInner { id: 12, version: 0 } }
2026-10-01T01:15:31.000000Z  WARN kokewm_core::output::drm: IN_FENCE_FD is -1; the display \
waits for the frame's implicit write fence point=91
2026-10-01T01:15:32.000000Z ERROR kokewm_core::output::drm: needs_sync: KMS cannot take the \
frame's fence as IN_FENCE_FD
2026-10-01T01:15:33.000000Z  WARN kokewm_core::app::tty: Unable to become drm master, \
assuming unprivileged mode
2026-10-01T01:15:34.000000Z ERROR smithay::backend::drm::device::fd: Unable to become drm \
master, assuming unprivileged mode
2026-10-01T01:15:35.000000Z  INFO calloop: Received an event for non-existent source
2026-10-01T01:15:36.000000Z  WARN Unable to become drm master, assuming unprivileged mode
";

    #[test]
    fn tty_report_applies_the_log_allowlist() {
        let events = events(LOG);
        for run in ["check", "smoke", "pattern-ccs", "clients", "roundtrip"] {
            let screened = screen(&events, run);
            let unexpected: Vec<&str> = screened.unexpected.iter().map(|e| e.text).collect();
            assert_eq!(
                unexpected,
                [
                    "Failed to destroy old mode property blob: Invalid argument (os error 22)",
                    "IN_FENCE_FD is -1; the display waits for the frame's implicit write fence \
                     point=91",
                    "needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD",
                    "Unable to become drm master, assuming unprivileged mode",
                    "Unable to become drm master, assuming unprivileged mode",
                    "Unable to become drm master, assuming unprivileged mode",
                ],
                "{run}: another module, another level, another error, or no module that can \
                 be read, is not allowed"
            );
            assert_eq!(screened.unexpected[3].target, "kokewm_core::app::tty");
            assert_eq!(screened.unexpected[5].target, "");
            let counts: Vec<usize> = screened.allowed.iter().map(|(_, n)| *n).collect();
            assert_eq!(counts, [1, 1, 1], "{run}");
            assert!(screened.allowed[0].0.contains("drm master"));
            assert!(screened.allowed[1].0.contains("mode property blob"));
            assert!(screened.allowed[2].0.contains("calloop"));
        }
    }

    /// Smithay's WARN of a refused modeset test, with the request and the error on the
    /// lines after it.
    const MODESET_TEST_FAILED: &str = "\
2026-10-01T01:15:20.000000Z  WARN drm_atomic{crtc=crtc::Handle(151)}: \
smithay::backend::drm::surface::atomic: New screen configuration invalid!:
\tAtomicRequest { .. }
\tPermission denied (os error 13)

";
    /// kokewm's refusal of that frame for the session, with lines of Smithay and kokewm's
    /// DEBUG lines before it.
    const REFUSED_FOR_THE_SESSION: &str = "\
2026-10-01T01:15:20.000050Z  INFO smithay::backend::drm::compositor: a line in between
2026-10-01T01:15:20.000080Z DEBUG kokewm_core::app::runtime: a line in between
2026-10-01T01:15:20.000100Z  INFO kokewm_core::app::tty: KMS refused a frame while the \
session goes away error=KMS rejected the frame
";
    const RETRYING: &str = "\
2026-10-01T01:15:20.000100Z  WARN kokewm_core::app::tty: KMS refused a frame; retrying \
error=KMS rejected the frame
";
    const PAUSED: &str = "\
2026-10-01T01:15:20.001000Z  INFO kokewm_core::app::tty: session paused n=1
";
    const ACTIVATED: &str = "\
2026-10-01T01:15:25.000000Z  INFO kokewm_core::app::tty: session activated n=1
";

    /// Smithay warns of a modeset whose TEST_ONLY commit KMS refused once logind dropped
    /// the DRM master: expected only as part of a frame kokewm took as refused for the
    /// session, its next line at INFO or above, with a pause after that refusal before the
    /// next activation (as for kokewm's own refusals).
    #[test]
    fn a_refused_modeset_test_is_allowed_only_before_kokewms_refusal_for_the_session() {
        let refused = [MODESET_TEST_FAILED, REFUSED_FOR_THE_SESSION].concat();
        let log = [ACTIVATED, &refused, PAUSED, ACTIVATED].concat();
        let logged = events(&log);
        let screened = screen(&logged, "roundtrip");
        assert!(screened.unexpected.is_empty(), "{screened:?}");
        assert_eq!(screened.allowed.len(), 1, "{screened:?}");
        assert!(
            screened.allowed[0]
                .0
                .starts_with("WARN smithay::backend::drm::surface::atomic: New screen"),
            "{screened:?}"
        );
        for (why, log, also_unexpected) in [
            ("at the end", [PAUSED, ACTIVATED, &refused].concat(), None),
            (
                "an activation first",
                [&refused, ACTIVATED, PAUSED].concat(),
                None,
            ),
            ("while paused", [PAUSED, &refused, ACTIVATED].concat(), None),
            (
                "no refusal of kokewm's",
                [ACTIVATED, MODESET_TEST_FAILED, PAUSED].concat(),
                None,
            ),
            (
                "kokewm retried the frame",
                [ACTIVATED, MODESET_TEST_FAILED, RETRYING, PAUSED].concat(),
                Some("KMS refused a frame; retrying error=KMS rejected the frame"),
            ),
        ] {
            let logged = events(&log);
            let unexpected: Vec<&str> = screen(&logged, "roundtrip")
                .unexpected
                .iter()
                .map(|e| e.text)
                .collect();
            let expected: Vec<&str> = ["New screen configuration invalid!:"]
                .into_iter()
                .chain(also_unexpected)
                .collect();
            assert_eq!(unexpected, expected, "{why}");
        }
    }

    /// kokewm's WARN of an activation at a resume that failed and is retried by a reset, as
    /// in U2's roundtrip, with the reset's DEBUG line.
    const ACTIVATION_RETRIED: &str = "\
2026-10-01T01:15:24.000000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error: Failed to disable connectors on device `Some(\"/dev/dri/card1\")` \
(Permission denied (os error 13)) retry_in_ms=100
2026-10-01T01:15:24.100000Z DEBUG kokewm_core::backend::tty::kms: kms state reset \
path=/dev/dri/card1 after=\"a failed activation\"
";
    const ACTIVATION_GIVEN_UP: &str = "\
2026-10-01T01:15:24.700000Z ERROR kokewm_core::app::tty: activating the KMS device failed; \
giving up e=DRM access error: Failed to disable connectors on device `Some(\"/dev/dri/card1\")` \
(Permission denied (os error 13))
";
    const ACTIVATED_WHILE_EXITING: &str = "\
2026-10-01T01:15:25.000000Z  INFO kokewm_core::app::tty: session activated while exiting n=1
";

    /// kokewm retries a failed activation at a resume (the designed retry, accepted in U2):
    /// its WARN is expected only while the session is paused and the activation then
    /// succeeds, kokewm's next session line, before another pause or its giving up.
    #[test]
    fn a_retried_activation_is_allowed_only_when_it_succeeds_before_the_next_pause() {
        let log = [
            ACTIVATED,
            PAUSED,
            ACTIVATION_RETRIED,
            ACTIVATION_RETRIED,
            ACTIVATED,
        ]
        .concat();
        let logged = events(&log);
        let screened = screen(&logged, "roundtrip");
        assert!(screened.unexpected.is_empty(), "{screened:?}");
        assert_eq!(screened.allowed.len(), 1, "{screened:?}");
        assert!(
            screened.allowed[0].0.starts_with(
                "WARN kokewm_core::app::tty: activating the KMS device failed; retrying ("
            ),
            "{screened:?}"
        );
        assert_eq!(screened.allowed[0].1, 2, "{screened:?}");
        for (why, log, also_unexpected) in [
            ("at the end", [PAUSED, ACTIVATION_RETRIED].concat(), None),
            (
                "a pause first",
                [PAUSED, ACTIVATION_RETRIED, PAUSED, ACTIVATED].concat(),
                None,
            ),
            (
                "given up",
                [PAUSED, ACTIVATION_RETRIED, ACTIVATION_GIVEN_UP].concat(),
                Some("activating the KMS device failed; giving up"),
            ),
            (
                "given up before an activation",
                [PAUSED, ACTIVATION_RETRIED, ACTIVATION_GIVEN_UP, ACTIVATED].concat(),
                Some("activating the KMS device failed; giving up"),
            ),
            (
                "activated while exiting",
                [PAUSED, ACTIVATION_RETRIED, ACTIVATED_WHILE_EXITING].concat(),
                None,
            ),
            (
                "no pause before it",
                [ACTIVATED, ACTIVATION_RETRIED, ACTIVATED].concat(),
                None,
            ),
            (
                "after a resume",
                [PAUSED, ACTIVATED, ACTIVATION_RETRIED, ACTIVATED].concat(),
                None,
            ),
        ] {
            let logged = events(&log);
            let unexpected: Vec<&str> = screen(&logged, "roundtrip")
                .unexpected
                .iter()
                .map(|e| {
                    e.text
                        .split_once(" e=")
                        .map_or(e.text, |(message, _)| message)
                })
                .collect();
            let expected: Vec<&str> = ["activating the KMS device failed; retrying"]
                .into_iter()
                .chain(also_unexpected)
                .collect();
            assert_eq!(unexpected, expected, "{why}");
        }
    }

    /// Smithay's WARN when KMS refused the new scanout buffers of a switch of depth
    /// (`DrmCompositor::set_format`'s TEST_ONLY commit, M1b T1).
    const FORMAT_REFUSED: &str = "\
2026-10-02T01:15:20.000000Z  WARN drm_compositor{crtc=crtc::Handle(151)}: \
smithay::backend::drm::compositor: Mode-setting failed with buffer format Format { code: XR30, \
modifier: I915_4_TILED_DG2_RC_CCS_CC }: DRM access error: Error testing state on device \
`Some(\"/dev/dri/card1\")` (Invalid argument (os error 22))
";
    /// kokewm's INFO asking for the buffers again without the clear-color modifier (T1).
    const SCANOUT_RETRY: &str = "\
2026-10-02T01:15:20.000100Z  INFO kokewm_core::output::drm::format: KMS refused the scanout \
buffers; asking again without the clear-color modifier fourcc=XR30 error=KMS rejected the frame
";
    /// Another line of kokewm at INFO, and its DEBUG and Smithay's INFO in between.
    const KOKEWM_INFO: &str = "\
2026-10-02T01:15:20.000200Z  INFO kokewm_core::app::tty: session paused n=1
";
    const IN_BETWEEN: &str = "\
2026-10-02T01:15:20.000050Z  INFO smithay::backend::drm::compositor: a line in between
2026-10-02T01:15:20.000080Z DEBUG kokewm_core::output::drm: a line in between
";

    /// kokewm's INFO retrying a switch's refused first frame after `reset_state` (T3).
    fn full_state_retry() -> String {
        format!(
            "2026-10-02T01:15:20.000300Z  INFO {}: {} error=\"KMS rejected the frame\"\n",
            color::HDR,
            color::FULL_STATE_RETRY
        )
    }

    /// kokewm's WARN rolling back a switch whose `step` failed (T3).
    fn rollback(step: &str) -> String {
        format!(
            "2026-10-02T01:15:20.000400Z  WARN {}: {} step=\"{step}\" error=\"KMS rejected the \
             frame\"\n",
            color::HDR,
            color::STEP_FAILED
        )
    }

    /// The logs of the WARNs allowed only before a designed fallback of an HDR switch, each
    /// with the messages of its WARN and ERROR lines outside the allowlist in every run:
    /// Smithay's refused scanout buffers before kokewm's second ask (T1), and its refused
    /// modeset before kokewm's retry of a first frame (T3; not expected in a session, where
    /// those frames are page flips), not before the rollback. The same table checks the
    /// summary of `tty-run.sh`.
    fn switch_fallback_cases() -> Vec<(&'static str, String, Vec<&'static str>)> {
        let refused_buffers = "Mode-setting failed with buffer format";
        let refused_state = "New screen configuration invalid!:";
        let retry = full_state_retry();
        let other_module = retry.replace(color::HDR, "kokewm_core::app::tty");
        vec![
            (
                "the buffers asked again",
                [FORMAT_REFUSED, SCANOUT_RETRY].concat(),
                vec![],
            ),
            (
                "with other lines in between",
                [FORMAT_REFUSED, IN_BETWEEN, SCANOUT_RETRY].concat(),
                vec![],
            ),
            (
                "the second ask refused too",
                [FORMAT_REFUSED, SCANOUT_RETRY, FORMAT_REFUSED, KOKEWM_INFO].concat(),
                vec![refused_buffers],
            ),
            (
                "at the end",
                FORMAT_REFUSED.to_owned(),
                vec![refused_buffers],
            ),
            (
                "another line of kokewm first",
                [FORMAT_REFUSED, KOKEWM_INFO, SCANOUT_RETRY].concat(),
                vec![refused_buffers],
            ),
            (
                "the whole state refused before its retry",
                [MODESET_TEST_FAILED, IN_BETWEEN, &retry].concat(),
                vec![],
            ),
            (
                "the whole state refused before another line",
                [MODESET_TEST_FAILED, KOKEWM_INFO].concat(),
                vec![refused_state],
            ),
            (
                "the retry's message from another module",
                [MODESET_TEST_FAILED, &other_module].concat(),
                vec![refused_state],
            ),
            (
                "the buffers' WARN before the retry",
                [FORMAT_REFUSED, &retry].concat(),
                vec![refused_buffers],
            ),
            (
                "the retry refused too, before the rollback",
                [MODESET_TEST_FAILED, &rollback("other")].concat(),
                vec![refused_state, color::STEP_FAILED],
            ),
        ]
    }

    /// Smithay's WARNs at the designed fallbacks of an HDR switch (M1b T1, T3) are expected
    /// only when kokewm's next line at INFO or above is the fallback's INFO, in any run.
    #[test]
    fn the_warnings_of_a_switch_are_allowed_only_before_its_designed_fallback() {
        for (why, log, expected) in switch_fallback_cases() {
            let logged = events(&log);
            for run in ["hdr-toggle", "hdr-rollback", "smoke"] {
                let screened = screen(&logged, run);
                let unexpected: Vec<&str> = screened
                    .unexpected
                    .iter()
                    .map(|e| {
                        expected
                            .iter()
                            .find(|m| e.text.starts_with(*m))
                            .copied()
                            .unwrap_or(e.text)
                    })
                    .collect();
                assert_eq!(unexpected, expected, "{why} ({run})");
                if expected.is_empty() {
                    assert_eq!(screened.allowed.len(), 1, "{why}: {screened:?}");
                }
            }
        }
    }

    /// The logs of the rollback's WARN, each with the runs it is expected in: hdr-rollback's
    /// rollback of the first frame it refuses on purpose (`--debug-fail-hdr-first-frame`)
    /// only. The same table checks the summary of `tty-run.sh`.
    fn rollback_cases() -> Vec<(&'static str, String, &'static [&'static str])> {
        let elsewhere = rollback("first_frame").replace(color::HDR, "kokewm_core::app::tty");
        vec![
            (
                "the first frame and its retry refused",
                full_state_retry() + &rollback("first_frame"),
                &["hdr-rollback"],
            ),
            ("a refused Apply", rollback("apply"), &[]),
            ("a refused depth", rollback("set_format"), &[]),
            (
                "no step",
                rollback("first_frame").replace(" step=\"first_frame\"", ""),
                &[],
            ),
            ("another module", elsewhere, &[]),
        ]
    }

    /// kokewm's WARN rolling back a switch is expected only in hdr-rollback, whose second
    /// switch's first frame and its retry are refused on purpose, and only for that step.
    #[test]
    fn the_rollbacks_warning_is_allowed_only_in_hdr_rollback_for_its_first_frame() {
        for (why, log, runs) in rollback_cases() {
            let logged = events(&log);
            for run in ["hdr-rollback", "hdr-toggle", "smoke"] {
                let screened = screen(&logged, run);
                let unexpected: Vec<&str> = screened
                    .unexpected
                    .iter()
                    .map(|e| e.text.split_once(" step=").map_or(e.text, |(m, _)| m))
                    .map(|m| m.split_once(" error=").map_or(m, |(m, _)| m))
                    .collect();
                let expected: &[&str] = if runs.contains(&run) {
                    &[]
                } else {
                    &[color::STEP_FAILED]
                };
                assert_eq!(unexpected, expected, "{why} ({run})");
                if runs.contains(&run) {
                    assert_eq!(screened.allowed.len(), 1, "{why}: {screened:?}");
                    assert!(
                        screened.allowed[0].0.contains("hdr-rollback"),
                        "{why}: {screened:?}"
                    );
                }
            }
        }
    }

    /// kokewm's lines of a head driven, asked for again with implicit modifiers, and refused
    /// for good (the heads go back as they were), and the INFO of a head's new chain.
    fn head_line(level_and_message: &str, connector: &str) -> String {
        format!(
            "2026-10-05T01:15:00.300000Z {level_and_message} connector=\"{connector}\" \
             error=the first frame failed\n"
        )
    }
    fn driven(connector: &str) -> String {
        format!(
            "2026-10-05T01:15:00.300000Z  INFO kokewm_core::app::tty::outputs: head driven \
             connector=\"{connector}\" crtc=151 width=3840 height=2160 refresh_mhz=143998 \
             modifiers=Implicit\n"
        )
    }
    fn implicit_retry(connector: &str) -> String {
        head_line(
            " WARN kokewm_core::app::tty::outputs: KMS refused the head; asking again with \
             implicit modifiers",
            connector,
        )
    }
    fn rolled_back(connector: &str) -> String {
        head_line(
            " WARN kokewm_core::app::tty::outputs: KMS refused a head; driving the heads as \
             they were",
            connector,
        )
    }
    const CHAIN_REFUSED: &str = "\
2026-10-05T01:15:00.200000Z  WARN smithay::backend::drm::compositor: Mode-setting failed with \
buffer format Format { code: XR24, modifier: I915_4_TILED_DG2_RC_CCS_CC }: DRM access error
2026-10-05T01:15:00.200100Z  WARN smithay::backend::drm::compositor: Preferred format XR24 not \
available: TestFailed(crtc::Handle(151))
";
    const NEW_CHAIN: &str = "\
2026-10-05T01:15:00.250000Z  INFO kokewm_core::app::tty: scanout chain connector=521 \
fourcc=AR24 modifiers=[]
";

    /// The logs of a head's retry with implicit modifiers (m2-plan 3.22), each with the
    /// messages of its WARN and ERROR lines outside the allowlist in every run: the retry is
    /// expected when kokewm then drove that head, and Smithay's WARNs of the refusal right
    /// before the retry. The same table checks the summary of `tty-run.sh`.
    fn head_retry_cases() -> Vec<(&'static str, String, Vec<&'static str>)> {
        let refused_frame = "New screen configuration invalid!:";
        let retry = "KMS refused the head; asking again with implicit modifiers";
        vec![
            (
                "the first frame refused, then driven",
                [
                    MODESET_TEST_FAILED,
                    &implicit_retry("DP-2"),
                    &driven("DP-2"),
                ]
                .concat(),
                vec![],
            ),
            (
                "the chain refused, then driven",
                [
                    CHAIN_REFUSED,
                    IN_BETWEEN,
                    &implicit_retry("DP-2"),
                    &driven("DP-2"),
                ]
                .concat(),
                vec![],
            ),
            (
                "refused again, back as it was",
                [
                    MODESET_TEST_FAILED,
                    &implicit_retry("DP-2"),
                    MODESET_TEST_FAILED,
                    &rolled_back("DP-2"),
                    &driven("DP-2"),
                ]
                .concat(),
                vec![
                    retry,
                    refused_frame,
                    "KMS refused a head; driving the heads as they were",
                ],
            ),
            (
                "another head driven",
                [implicit_retry("DP-2"), driven("DP-4")].concat(),
                vec![retry],
            ),
            ("at the end", implicit_retry("DP-2"), vec![retry]),
            (
                "a format refused before another line",
                [CHAIN_REFUSED, NEW_CHAIN].concat(),
                vec!["Mode-setting failed with buffer format", "Preferred format"],
            ),
        ]
    }

    /// The lines of a wake from a suspend (M2 O6): the wake, a head driven again because it
    /// was not back, a head back or given up on, a flip abandoned.
    const WOKE: &str = "2026-10-05T01:17:00.000000Z  INFO kokewm_core::app::tty::wake: woke \
                        from a suspend slept_ms=20345\n";
    fn wake_line(text: &str, connector: &str) -> String {
        format!("2026-10-05T01:17:00.200000Z {text} connector={connector}\n")
    }
    fn not_back(connector: &str) -> String {
        wake_line(
            " WARN kokewm_core::app::tty::wake: the head is not back from the suspend; driving \
             it again",
            connector,
        )
    }
    fn back(connector: &str) -> String {
        wake_line(
            " INFO kokewm_core::app::tty::wake: the head is back from the suspend",
            connector,
        )
    }
    fn gave_up(connector: &str) -> String {
        wake_line(
            " WARN kokewm_core::app::tty::wake: the head did not come back from the suspend; \
             leaving it as it is",
            connector,
        )
    }
    fn abandoned(connector: &str) -> String {
        wake_line(
            " WARN kokewm_core::app::tty::wake: the flip pending across the suspend did not \
             complete; abandoning it",
            connector,
        )
    }

    /// The logs of a wake (M2 O6), each with the messages of its WARN and ERROR lines outside
    /// the allowlist in every run: a head driven again is expected when it is then back, and
    /// an abandoned flip pending across the suspend always. The same table checks the summary
    /// of `tty-run.sh`.
    fn wake_cases() -> Vec<(&'static str, String, Vec<&'static str>)> {
        let not_back_yet = "the head is not back from the suspend; driving it again";
        vec![
            (
                "driven again, then back",
                [WOKE, &not_back("DP-2"), &not_back("DP-2"), &back("DP-2")].concat(),
                vec![],
            ),
            (
                "driven again, then given up on",
                [WOKE, &not_back("DP-2"), &gave_up("DP-2")].concat(),
                vec![
                    not_back_yet,
                    "the head did not come back from the suspend; leaving it as it is",
                ],
            ),
            (
                "another head back",
                [WOKE, &not_back("DP-2"), &back("DP-4")].concat(),
                vec![not_back_yet],
            ),
            (
                "at the end",
                [WOKE, &not_back("DP-2")].concat(),
                vec![not_back_yet],
            ),
            (
                "a flip abandoned",
                [WOKE, &abandoned("DP-2"), &back("DP-2")].concat(),
                vec![],
            ),
        ]
    }

    /// The retry of a head not back from a suspend is expected only when that head is then
    /// back; the flip pending across the suspend that kokewm abandons is expected (M2 O6).
    #[test]
    fn a_wakes_retry_is_allowed_only_when_the_head_is_then_back() {
        for (why, log, expected) in wake_cases() {
            let logged = events(&log);
            for run in ["s6-suspend", "smoke"] {
                let screened = screen(&logged, run);
                let unexpected: Vec<&str> = screened
                    .unexpected
                    .iter()
                    .map(|e| {
                        expected
                            .iter()
                            .find(|m| e.text.starts_with(*m))
                            .copied()
                            .unwrap_or(e.text)
                    })
                    .collect();
                assert_eq!(unexpected, expected, "{why} ({run})");
            }
        }
    }

    /// The retry of a refused head with implicit modifiers, and Smithay's WARNs of the
    /// refusal before it, are expected only when kokewm then drove that head (M2 B4, O1).
    #[test]
    fn a_heads_retry_is_allowed_only_when_the_head_is_then_driven() {
        for (why, log, expected) in head_retry_cases() {
            let logged = events(&log);
            for run in ["s5a-144hz", "smoke"] {
                let screened = screen(&logged, run);
                let unexpected: Vec<&str> = screened
                    .unexpected
                    .iter()
                    .map(|e| {
                        expected
                            .iter()
                            .find(|m| e.text.starts_with(*m))
                            .copied()
                            .unwrap_or(e.text)
                    })
                    .collect();
                assert_eq!(unexpected, expected, "{why} ({run})");
            }
        }
    }

    /// The WARN of a GPU device loss is allowed only in the runs of the losses: s7a-lost, which
    /// injects them (m3-plan 7.1), the GPU hang, after which the driver may report one (7.2),
    /// and s8-lost and s9-lost, whose user injects them (m4-plan 7.1, m5a-plan 7.4); and only as
    /// kokewm's recovery logs it, not the give-up after too many losses.
    /// The script's summary screens it as tty_report does.
    #[test]
    fn a_loss_is_allowed_only_in_the_runs_of_the_losses() {
        let artifacts = Artifacts::new("tty_run_screening_losses");
        let log = "\
2026-10-09T01:15:10.000000Z  WARN kokewm_core::app::recovery: gpu lost cause=Injected
2026-10-09T01:15:10.400000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 epoch=1 \
timeline_from=420 outcome=idle devices=1
2026-10-09T01:15:50.000000Z  WARN kokewm_core::app::recovery: gpu lost
2026-10-09T01:15:51.000000Z  WARN kokewm_core::app::tty: gpu lost cause=Injected
2026-10-09T01:15:52.000000Z ERROR kokewm_core::app::recovery: gpu lost cause=Injected
2026-10-09T01:15:53.000000Z  WARN kokewm_core::app::recovery: gpu lost too often
2026-10-09T01:15:54.000000Z ERROR kokewm_core::app::recovery: gpu lost too often
";
        let logged = events(log);
        let hang = ["s7", "hang"].join("-");
        for (run, allowed) in [
            ("s7a-lost", 2),
            (hang.as_str(), 2),
            ("s8-lost", 2),
            ("s9-lost", 2),
            ("s9-edges", 0),
            ("s6-ime", 0),
            ("smoke", 0),
        ] {
            let screened = screen(&logged, run);
            assert_eq!(
                screened.unexpected.len(),
                6 - allowed,
                "{run}: {screened:?}"
            );
            let report: Vec<&str> = screened.unexpected.iter().map(|e| e.line).collect();
            let summary = crate::tty_run_script::outside_the_allowlist(
                &artifacts,
                &format!("{run}.log"),
                log,
                run,
            );
            assert_eq!(summary, report, "{run}");
        }
    }

    /// The WARN of kokeWM giving up on a service is allowed in s8-policy alone, whose user
    /// kills the policy host five times in 20 s for it (m4-plan 7.1); the script's summary
    /// screens it as tty_report does.
    #[test]
    fn a_give_up_is_allowed_only_in_s8_policy() {
        let artifacts = Artifacts::new("tty_run_screening_give_up");
        let log = "\
2026-10-20T01:16:20.000000Z  WARN kokewm_core::app::services: a service keeps failing; it is \
not started again until a restart is asked for service=PolicyHost
2026-10-20T01:16:21.000000Z  WARN kokewm_core::app::services: a service keeps failing
";
        let logged = events(log);
        for (run, allowed) in [("s8-policy", 1), ("s8-groups", 0), ("s6-policy", 0)] {
            let screened = screen(&logged, run);
            assert_eq!(
                screened.unexpected.len(),
                2 - allowed,
                "{run}: {screened:?}"
            );
            let report: Vec<&str> = screened.unexpected.iter().map(|e| e.line).collect();
            let summary = crate::tty_run_script::outside_the_allowlist(
                &artifacts,
                &format!("{run}.log"),
                log,
                run,
            );
            assert_eq!(summary, report, "{run}");
        }
    }

    /// S11's allowances are their runs' alone (m6-plan 7.1: the give-up of `sh s11.sh
    /// giveup`, the host cut by `sh s11.sh hang`, s11-outputs' refused configuration), and the
    /// script's summary on the TTY screens them as tty_report does.
    #[test]
    fn s11s_allowances_are_their_runs_and_the_script_screens_them_alike() {
        let artifacts = Artifacts::new("tty_run_screening_s11");
        let log = "\
2026-11-05T01:16:20.000000Z  WARN kokewm_core::app::services: a service keeps failing; it is \
not started again until a restart is asked for service=PolicyHost
2026-11-05T01:16:20.100000Z  WARN kokewm_core::app::policy: kokeWM gave up on the policy host: \
its own declarations apply
2026-11-05T01:16:30.000000Z  WARN kokewm_core::app::policy::remote: cutting the policy host \
connection=2 why=no pong
2026-11-05T01:16:40.000000Z  WARN kokewm_core::app::tty::heads_change: the heads change was \
refused; nothing changed refusal=over the HDR refresh held_us=812
";
        let logged = events(log);
        for (run, allowed) in [
            ("s11-workspaces", 2),
            ("s11-decor", 2),
            ("s11-glass", 3),
            ("s11-policy", 3),
            ("s11-outputs", 1),
            ("s11-taskbar", 0),
            ("s11-edges", 0),
        ] {
            let screened = screen(&logged, run);
            assert_eq!(
                screened.unexpected.len(),
                4 - allowed,
                "{run}: {screened:?}"
            );
            let report: Vec<&str> = screened.unexpected.iter().map(|e| e.line).collect();
            let summary = crate::tty_run_script::outside_the_allowlist(
                &artifacts,
                &format!("{run}.log"),
                log,
                run,
            );
            assert_eq!(summary, report, "{run}");
        }
    }

    /// The summary of `tty-run.sh` screens as tty_report does: the plain allowlist, the
    /// activation retries before a resume, the WARNs of an HDR switch, hdr-rollback's
    /// rollback, and a head's retry with implicit modifiers. (It allows
    /// Smithay's refused modeset test for the session more simply, which is left out.)
    #[test]
    fn the_scripts_summary_screens_as_tty_report_does() {
        let artifacts = Artifacts::new("tty_run_screening");
        let mut logs: Vec<(&str, String)> = vec![
            ("the plain allowlist", LOG.to_owned()),
            (
                "retries before a resume",
                [
                    ACTIVATED,
                    PAUSED,
                    ACTIVATION_RETRIED,
                    ACTIVATION_RETRIED,
                    ACTIVATED,
                ]
                .concat(),
            ),
            ("a retry at the end", [PAUSED, ACTIVATION_RETRIED].concat()),
            (
                "a retry before a pause",
                [PAUSED, ACTIVATION_RETRIED, PAUSED, ACTIVATED].concat(),
            ),
            (
                "a retry given up",
                [PAUSED, ACTIVATION_RETRIED, ACTIVATION_GIVEN_UP, ACTIVATED].concat(),
            ),
            (
                "a retry while exiting",
                [PAUSED, ACTIVATION_RETRIED, ACTIVATED_WHILE_EXITING].concat(),
            ),
            (
                "a retry after a resume",
                [PAUSED, ACTIVATED, ACTIVATION_RETRIED, ACTIVATED].concat(),
            ),
        ];
        logs.extend(
            switch_fallback_cases()
                .into_iter()
                .map(|(why, log, _)| (why, log)),
        );
        logs.extend(rollback_cases().into_iter().map(|(why, log, _)| (why, log)));
        logs.extend(
            head_retry_cases()
                .into_iter()
                .map(|(why, log, _)| (why, log)),
        );
        logs.extend(wake_cases().into_iter().map(|(why, log, _)| (why, log)));
        for (n, (why, log)) in logs.iter().enumerate() {
            let logged = events(log);
            for run in ["hdr-toggle", "hdr-rollback"] {
                let report: Vec<&str> = screen(&logged, run)
                    .unexpected
                    .iter()
                    .map(|e| e.line)
                    .collect();
                let summary = crate::tty_run_script::outside_the_allowlist(
                    &artifacts,
                    &format!("{n}.log"),
                    log,
                    run,
                );
                assert_eq!(summary, report, "{why} ({run})");
            }
        }
    }
}
