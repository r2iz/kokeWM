// SPDX-License-Identifier: GPL-3.0-or-later
//! The connector color of a TTY run (M1b), from kokewm's INFO lines: the max bpc its start
//! found on the connector, the state each write read back, the HDR switches, and the
//! guard's restore of the SDR default at the exit.

use std::fmt;

use super::kokewm_log::{Level, LogEvent};
use super::session::{ACTIVATED, PAUSED};

/// The module of the HDR switches (`app::tty::hdr`, M1b T3).
pub(crate) const HDR: &str = "kokewm_core::app::tty::hdr";
/// T3's INFO as a switch starts, with `n=`, `from=` and `to=`.
pub(crate) const SWITCH_STARTED: &str = "color switch";
/// T3's INFO as a switch ends, its one line: its target `to=`, what the output `shows=`,
/// whether it `rolled_back=` and whether that `rollback_failed=`, with its step times, the
/// Apply's blocking time, how its first frame reached the screen (`first_frame=`), the link
/// status and VRR_ENABLED.
pub(crate) const SWITCH_DONE: &str = "color switch done";
/// T3's INFO when the display refused a switch's first frame (the goal's or the
/// rollback's) and kokewm presents it again after Smithay's `reset_state`: within the
/// session a page flip of the full frame, no modeset ("the whole state" in the message).
pub(crate) const FULL_STATE_RETRY: &str =
    "the first frame of the color switch was refused; presenting it again with the whole state";
/// T3's WARN when a step of a switch failed (`step=apply|set_format|first_frame`) and it rolls
/// back.
pub(crate) const STEP_FAILED: &str = "a step of the color switch failed; rolling back";

/// What a connector color state shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// The SDR default: Colorspace Default, no HDR metadata, max bpc 8.
    Sdr,
    /// HDR10: Colorspace BT2020_RGB, the HDR metadata of the PQ EOTF (ST 2084), max bpc 10.
    Hdr,
}

/// A switch of the HDR mode, by its target.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Switch {
    /// The output shows the target.
    Done(Shown),
    /// The switch failed and rolled back: the output shows what it showed before.
    RolledBack(Shown),
    /// The display refused the black frame: nothing was applied, and the output shows what
    /// it showed before.
    Abandoned(Shown),
    /// The rollback failed too: the output's color is unknown, and the session ends (exit
    /// code 4).
    RollbackFailed(Shown),
}

/// The guard's restore line at kokewm's exit.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Restore {
    /// It wrote the SDR default and read it back.
    Ok,
    /// The session was paused: nothing could be written.
    SkippedSessionPaused,
    /// KMS refused the SDR default.
    Failed,
}

/// A connector color state written and read back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    /// `None` for a state that is neither the SDR default nor HDR10.
    pub(crate) shown: Option<Shown>,
    pub(crate) line: String,
}

/// The color events of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColorEvents {
    /// The connector's max bpc as the start found it, as logged.
    pub(crate) found_max_bpc: Option<String>,
    /// Each write, in order.
    pub(crate) written: Vec<Written>,
    /// VRR_ENABLED as each write read it back, as logged.
    pub(crate) vrr_enabled: Vec<String>,
    pub(crate) switches: Vec<Switch>,
    /// The fields of each switch's line, in order: its steps, for the reader.
    pub(crate) switch_lines: Vec<String>,
    pub(crate) restores: Vec<Restore>,
    /// What each resume's activation wrote, in order: the last write logged while the
    /// session was paused before it (an activation writes the connector color before
    /// kokewm logs `session activated`), or `None`.
    pub(crate) resumes: Vec<Option<Written>>,
}

/// The module of the connector's color lines (`backend::tty::kms`, M1b T2).
const KMS: &str = "kokewm_core::backend::tty::kms";
/// The module of the guard's restore lines (`app::tty`, M1b T2).
const TTY: &str = "kokewm_core::app::tty";

/// The color events among `events`.
pub(crate) fn color_events(events: &[LogEvent<'_>]) -> ColorEvents {
    let mut color = ColorEvents::default();
    // While the session is paused: the last write since the pause.
    let mut paused: Option<Option<Written>> = None;
    for event in events.iter().filter(|e| e.level >= Level::Info) {
        if event.logged_in(KMS) && event.says("color properties") {
            color.found_max_bpc = color
                .found_max_bpc
                .or_else(|| event.field("max_bpc").map(str::to_owned));
        } else if event.logged_in(KMS) && event.says("connector color") {
            let written = Written {
                shown: shown(event),
                line: event.line.to_owned(),
            };
            if let Some(last) = &mut paused {
                *last = Some(written.clone());
            }
            color.written.push(written);
            color
                .vrr_enabled
                .extend(event.field("vrr_enabled").map(str::to_owned));
        } else if event.logged_in(TTY) && event.says(PAUSED) {
            paused = Some(None);
        } else if event.logged_in(TTY) && event.says(ACTIVATED) {
            color.resumes.extend(paused.take());
        } else if event.logged_in(TTY) && event.says("color restore ok") {
            color.restores.push(Restore::Ok);
        } else if event.logged_in(TTY) && event.says("color restore skipped: session paused") {
            color.restores.push(Restore::SkippedSessionPaused);
        } else if event.logged_in(TTY) && event.says("color restore failed") {
            color.restores.push(Restore::Failed);
        } else if event.logged_in(HDR) && event.says(SWITCH_DONE) {
            color.switches.extend(switch(event));
            color
                .switch_lines
                .push(event.text[SWITCH_DONE.len()..].trim_start().to_owned());
        }
    }
    color
}

/// The value of `event`'s field `key` without the quotes the log puts around a string.
fn unquoted<'a>(event: &LogEvent<'a>, key: &str) -> Option<&'a str> {
    event.field(key).map(|value| value.trim_matches('"'))
}

/// How the switch of a `color switch done` line ended, by its target; `None` without one.
fn switch(event: &LogEvent<'_>) -> Option<Switch> {
    let choice = |key| match unquoted(event, key) {
        Some("sdr") => Some(Shown::Sdr),
        Some("hdr") => Some(Shown::Hdr),
        _ => None,
    };
    let flag = |key| unquoted(event, key) == Some("true");
    let to = choice("to")?;
    Some(if flag("rollback_failed") {
        Switch::RollbackFailed(to)
    } else if choice("shows") == Some(to) {
        Switch::Done(to)
    } else if flag("rolled_back") {
        Switch::RolledBack(to)
    } else {
        Switch::Abandoned(to)
    })
}

/// What the connector color state of a `connector color` line shows, if it is the SDR
/// default or HDR10.
pub(crate) fn shown(event: &LogEvent<'_>) -> Option<Shown> {
    // Whether the HDR metadata, if any, is of the PQ EOTF: its first word.
    let pq = unquoted(event, "hdr_metadata").map(|m| m.split(' ').next() == Some("eotf=ST2084"));
    match (event.field("colorspace"), pq, event.field("max_bpc")) {
        (Some("Default"), None, Some("8")) => Some(Shown::Sdr),
        (Some("Bt2020Rgb"), Some(true), Some("10")) => Some(Shown::Hdr),
        _ => None,
    }
}

impl ColorEvents {
    /// What the writes showed in order, each repeat left out: `None` for a state that is
    /// neither the SDR default nor HDR10.
    pub(crate) fn sequence(&self) -> Vec<Option<Shown>> {
        let mut sequence: Vec<Option<Shown>> = self.written.iter().map(|w| w.shown).collect();
        sequence.dedup();
        sequence
    }
}

impl Shown {
    /// The scanout fourcc of this state's depth.
    pub(crate) fn fourcc(self) -> &'static str {
        match self {
            Self::Sdr => "XR24",
            Self::Hdr => "XR30",
        }
    }
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Sdr => "SDR",
            Self::Hdr => "HDR",
        })
    }
}

impl fmt::Display for Switch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Done(to) => write!(f, "to {to}"),
            Self::RolledBack(to) => write!(f, "to {to} rolled back"),
            Self::Abandoned(to) => write!(f, "to {to} abandoned"),
            Self::RollbackFailed(to) => write!(f, "to {to} rollback failed"),
        }
    }
}

impl fmt::Display for Restore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ok => "ok",
            Self::SkippedSessionPaused => "skipped: session paused",
            Self::Failed => "failed",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ColorEvents, FULL_STATE_RETRY, HDR, Restore, SWITCH_DONE, SWITCH_STARTED, Shown, Switch,
        color_events,
    };
    use crate::tty_report::kokewm_log::events;

    /// The color lines of HDR switches as kokewm logs them (M1b T2, T3: string values are
    /// quoted, as in `modifier_name="LINEAR"` of S3's logs).
    #[test]
    fn the_color_lines_are_read_from_kokewms_log() {
        let log = format!(
            "\
2026-10-02T01:15:00.250000Z  INFO kokewm_core::backend::tty::kms: color properties \
colorspace=true bt2020_rgb=true hdr_output_metadata=true max_bpc=10 broadcast_rgb=\"Automatic\"
2026-10-02T01:15:00.260000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Default max_bpc=8 vrr_enabled=false
2026-10-02T01:15:10.000000Z  INFO {HDR}: {SWITCH_STARTED} n=1 from=\"sdr\" to=\"hdr\"
2026-10-02T01:15:10.100000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084 max_cll=1107 max_fall=972\" max_bpc=10 \
vrr_enabled=false
2026-10-02T01:15:10.200000Z  INFO {HDR}: {SWITCH_DONE} n=1 from=\"sdr\" to=\"hdr\" \
shows=\"hdr\" rolled_back=false rollback_failed=false completed_on_resume=false black_ms=33.1 \
apply_ms=121.4 set_format_ms=2.2 first_frame=\"flip\" first_frame_ms=16.7 \
link_status=\"good\" vrr_enabled=false total_ms=190.5
2026-10-02T01:15:10.300000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb max_bpc=10
2026-10-02T01:15:10.400000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084\" max_bpc=10 vrr_enabled=true
2026-10-02T01:15:10.500000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb hdr_metadata=\"eotf=SDR max_cll=1107 max_fall=972\" max_bpc=10
2026-10-02T01:15:20.000000Z  INFO {HDR}: {SWITCH_STARTED} n=2 from=\"hdr\" to=\"sdr\"
2026-10-02T01:15:20.010000Z  INFO {HDR}: {FULL_STATE_RETRY} error=\"KMS rejected the frame\"
2026-10-02T01:15:20.020000Z  WARN {HDR}: a step of the color switch failed; rolling back \
step=\"first_frame\" error=\"KMS rejected the frame\"
2026-10-02T01:15:20.030000Z  INFO {HDR}: {SWITCH_DONE} n=2 from=\"hdr\" to=\"sdr\" \
shows=\"hdr\" rolled_back=true rollback_failed=false completed_on_resume=false \
first_frame=\"refused\" total_ms=420.0
2026-10-02T01:15:30.000000Z  INFO {HDR}: {SWITCH_STARTED} n=3 from=\"hdr\" to=\"sdr\"
2026-10-02T01:15:30.010000Z  WARN {HDR}: color switch abandoned: the black frame was refused
2026-10-02T01:15:30.020000Z  INFO {HDR}: {SWITCH_DONE} n=3 from=\"hdr\" to=\"sdr\" \
shows=\"hdr\" rolled_back=false rollback_failed=false completed_on_resume=false total_ms=20.0
2026-10-02T01:15:40.000000Z  INFO {HDR}: {SWITCH_STARTED} n=4 from=\"hdr\" to=\"sdr\"
2026-10-02T01:15:40.010000Z  INFO {HDR}: {FULL_STATE_RETRY} error=\"KMS rejected the frame\"
2026-10-02T01:15:40.020000Z  INFO {HDR}: {SWITCH_DONE} n=4 from=\"hdr\" to=\"sdr\" \
shows=\"hdr\" rolled_back=true rollback_failed=true completed_on_resume=false total_ms=500.0
2026-10-02T01:15:40.030000Z ERROR {HDR}: the rollback of the color switch failed; the \
output's color is unknown shows=\"hdr\"
2026-10-02T01:15:40.100000Z DEBUG kokewm_core::app::tty: color restore ok
2026-10-02T01:15:40.200000Z  INFO kokewm_core::app::tty: color restore ok read_back=ReadBack \
{{ .. }}
2026-10-02T01:15:40.300000Z  INFO kokewm_core::app::tty: color restore skipped: session paused
2026-10-02T01:15:40.400000Z ERROR kokewm_core::app::tty: color restore failed e=KMS refused
2026-10-02T01:15:40.500000Z  INFO kokewm_core::backend::tty: connector color colorspace=Default \
max_bpc=8
2026-10-02T01:15:40.600000Z  INFO kokewm_core::app::tty: {SWITCH_DONE} n=5 to=\"sdr\" \
shows=\"sdr\"
"
        );
        let color = color_events(&events(&log));
        let shown: Vec<Option<Shown>> = color.written.iter().map(|w| w.shown).collect();
        assert_eq!(
            shown,
            [
                Some(Shown::Sdr),
                Some(Shown::Hdr),
                None,
                Some(Shown::Hdr),
                None
            ],
            "HDR10 needs the metadata of the PQ EOTF; another module's line is no write"
        );
        assert_eq!(
            color.sequence(),
            [
                Some(Shown::Sdr),
                Some(Shown::Hdr),
                None,
                Some(Shown::Hdr),
                None
            ]
        );
        assert_eq!(color.found_max_bpc.as_deref(), Some("10"));
        assert_eq!(color.vrr_enabled, ["false", "false", "true"]);
        assert!(color.resumes.is_empty(), "no pause");
        assert_eq!(
            color.switches,
            [
                Switch::Done(Shown::Hdr),
                Switch::RolledBack(Shown::Sdr),
                Switch::Abandoned(Shown::Sdr),
                Switch::RollbackFailed(Shown::Sdr),
            ],
            "by the target, what the output shows and the rollback; another module's line is \
             no switch"
        );
        assert_eq!(color.switch_lines.len(), 4);
        assert!(
            color.switch_lines[0].starts_with("n=1 from=\"sdr\" to=\"hdr\" shows=\"hdr\"")
                && color.switch_lines[0].ends_with(" total_ms=190.5"),
            "{:?}",
            color.switch_lines
        );
        assert_eq!(
            color.restores,
            [Restore::Ok, Restore::SkippedSessionPaused, Restore::Failed],
            "not at DEBUG"
        );
        assert_eq!(color_events(&[]), ColorEvents::default());
    }

    /// S4's hdr-rollback (2026-10-03, its lines as logged, in Smithay's `drm_atomic` span):
    /// switch 2's first frame and its retry were refused on purpose, before KMS, and the
    /// switch rolled back to HDR, whose first frame flipped.
    #[test]
    fn s4s_hdr_rollback_lines_are_read_as_its_switches() {
        let log = "\
2026-10-02T15:56:18.085771Z  INFO kokewm_core::app::tty::hdr: color switch n=1 from=\"sdr\" to=\"hdr\"
2026-10-02T15:56:18.499405Z  INFO drm_atomic: kokewm_core::backend::tty::kms: connector color colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084 primaries=R(0.70800,0.29200) G(0.17000,0.79700) B(0.13100,0.04600) white=(0.31270,0.32900) mastering=1107/0.1064 max_cll=1107 max_fall=972\" max_bpc=10 vrr_enabled=false
2026-10-02T15:56:18.500390Z  INFO drm_atomic: kokewm_core::output::drm::kms: scanout buffer fourcc=XR30 modifier=0x10000000000000c modifier_name=\"I915_4_TILED_DG2_RC_CCS_CC\" candidates=[\"0x10000000000000c\", \"0x10000000000000a\", \"0x100000000000009\", \"0x0\"]
2026-10-02T15:56:18.530813Z  INFO drm_atomic: kokewm_core::app::tty::hdr: color switch done n=1 from=\"sdr\" to=\"hdr\" shows=\"hdr\" rolled_back=false rollback_failed=false completed_on_resume=false black_ms=7.705559 apply_ms=405.92864099999997 set_format_ms=0.248341 first_frame=\"flip\" first_frame_ms=31.079553 link_status=\"good\" vrr_enabled=false total_ms=445.013834
2026-10-02T15:56:33.085767Z  INFO kokewm_core::app::tty::hdr: color switch n=2 from=\"hdr\" to=\"sdr\"
2026-10-02T15:56:33.222509Z  INFO drm_atomic: kokewm_core::backend::tty::kms: connector color colorspace=Default max_bpc=8 vrr_enabled=false
2026-10-02T15:56:33.222788Z  INFO drm_atomic: kokewm_core::app::tty::hdr: --debug-fail-hdr-first-frame: the display refuses this switch's first frame and its retry n=2
2026-10-02T15:56:33.223324Z  INFO drm_atomic: kokewm_core::output::drm::kms: scanout buffer fourcc=XR24 modifier=0x10000000000000c modifier_name=\"I915_4_TILED_DG2_RC_CCS_CC\" candidates=[\"0x10000000000000c\", \"0x10000000000000a\", \"0x100000000000009\", \"0x0\"]
2026-10-02T15:56:33.223351Z  INFO drm_atomic: kokewm_core::app::tty::hdr: the first frame of the color switch was refused; presenting it again with the whole state error=\"KMS rejected the frame: KMS: an injected refusal of the commit\"
2026-10-02T15:56:33.223999Z  WARN drm_atomic: kokewm_core::app::tty::hdr: a step of the color switch failed; rolling back step=\"first_frame\" error=\"KMS rejected the frame: KMS: an injected refusal of the commit\"
2026-10-02T15:56:33.342394Z  INFO drm_atomic: kokewm_core::backend::tty::kms: connector color colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084 primaries=R(0.70800,0.29200) G(0.17000,0.79700) B(0.13100,0.04600) white=(0.31270,0.32900) mastering=1107/0.1064 max_cll=1107 max_fall=972\" max_bpc=10 vrr_enabled=false
2026-10-02T15:56:33.343275Z  INFO drm_atomic: kokewm_core::output::drm::kms: scanout buffer fourcc=XR30 modifier=0x10000000000000c modifier_name=\"I915_4_TILED_DG2_RC_CCS_CC\" candidates=[\"0x10000000000000c\", \"0x10000000000000a\", \"0x100000000000009\", \"0x0\"]
2026-10-02T15:56:33.343396Z DEBUG drm_atomic: kokewm_core::app::tty: KMS refused a frame of the color switch error=KMS rejected the frame: KMS: an injected refusal of the commit
2026-10-02T15:56:33.343421Z DEBUG drm_atomic: kokewm_core::app::tty: KMS refused a frame of the color switch error=KMS rejected the frame: KMS: an injected refusal of the commit
2026-10-02T15:56:33.357062Z  INFO drm_atomic: kokewm_core::app::tty::hdr: color switch done n=2 from=\"hdr\" to=\"sdr\" shows=\"hdr\" rolled_back=true rollback_failed=false completed_on_resume=false black_ms=12.680479 apply_ms=124.067102 set_format_ms=0.22027 first_frame=\"refused\" rollback_apply_ms=118.40975900000001 link_status=\"good\" vrr_enabled=false total_ms=271.26847100000003
";
        let color = color_events(&events(log));
        assert_eq!(
            color.switches,
            [Switch::Done(Shown::Hdr), Switch::RolledBack(Shown::Sdr)]
        );
        assert_eq!(
            color.sequence(),
            [Some(Shown::Hdr), Some(Shown::Sdr), Some(Shown::Hdr)]
        );
        assert_eq!(color.switch_lines.len(), 2);
    }

    /// An activation writes the connector color before kokewm logs `session activated`:
    /// each resume's is the last write logged while its pause lasted. A pause that no
    /// activation ends (the exit) and an activation while exiting are no resumes.
    #[test]
    fn each_resume_has_the_last_color_its_activation_wrote() {
        let log = "\
2026-10-02T01:15:00.260000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084\" max_bpc=10
2026-10-02T01:15:20.000000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-02T01:15:25.000000Z  WARN kokewm_core::app::tty: activating the KMS device failed; \
retrying e=DRM access error retry_in_ms=100
2026-10-02T01:15:25.100000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Default max_bpc=8
2026-10-02T01:15:25.200000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084\" max_bpc=10
2026-10-02T01:15:25.300000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-02T01:15:40.000000Z  INFO kokewm_core::app::tty: session paused n=2
2026-10-02T01:15:45.000000Z  INFO kokewm_core::app::tty: session activated n=2
2026-10-02T01:15:46.000000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084\" max_bpc=10
2026-10-02T01:16:00.000000Z  INFO kokewm_core::app::tty: session paused n=3
2026-10-02T01:16:01.000000Z  INFO kokewm_core::backend::tty::kms: connector color \
colorspace=Default max_bpc=8
2026-10-02T01:16:01.100000Z  INFO kokewm_core::app::tty: session activated while exiting n=3
2026-10-02T01:16:01.200000Z  INFO kokewm_core::app::tty: session paused n=4
";
        let color = color_events(&events(log));
        let resumes: Vec<Option<Option<Shown>>> = color
            .resumes
            .iter()
            .map(|w| w.as_ref().map(|w| w.shown))
            .collect();
        assert_eq!(resumes, [Some(Some(Shown::Hdr)), None]);
        assert!(
            color.resumes[0]
                .as_ref()
                .is_some_and(|w| w.line.starts_with("2026-10-02T01:15:25.200000Z ")),
            "{:?}",
            color.resumes
        );
    }
}
