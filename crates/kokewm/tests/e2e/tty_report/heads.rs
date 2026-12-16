// SPDX-License-Identifier: GPL-3.0-or-later
//! The heads of an M2 TTY run, from kokewm's lines (m2-plan 3.21, 3.22; B4, O1): the heads
//! it drove and in which mode, the designed retry of a refused head with implicit
//! modifiers, the heads it turned off or KMS refused, and, at `--tty-check`, the monitor
//! each connected head shows (B7).

use std::str::FromStr;

use super::kokewm_log::{Level, LogEvent};

/// The configurator of the TTY's heads, which logs them.
pub(crate) const OUTPUTS: &str = "kokewm_core::app::tty::outputs";
pub(crate) const DRIVEN: &str = "head driven";
const TURNED_OFF: &str = "head turned off";
/// The WARN of the designed retry: KMS refused the head's chain or first frame, and it is
/// asked for once more with the renderer's implicit modifier.
pub(crate) const IMPLICIT_RETRY: &str =
    "KMS refused the head; asking again with implicit modifiers";
/// The WARN of a head KMS refused for good: the heads go back as they were.
const ROLLED_BACK: &str = "KMS refused a head; driving the heads as they were";
/// The ERROR of a head the rollback could not drive again.
const OFF_FOR_GOOD: &str = "the head cannot be driven again as it was; it is off";
/// The TTY mode, whose start leaves a refused head off and whose activation drives again
/// the heads it wants.
const TTY: &str = "kokewm_core::app::tty";
const STAYS_OFF: &str = "the head cannot be driven; it stays off";
const NOT_AS_WANTED: &str = "the heads cannot be driven as wanted";
/// `--tty-check`'s INFO naming a connected head's monitor.
const START: &str = "kokewm_core::app::tty::start";
const IDENTIFIED: &str = "output identity";

/// A head kokewm drove.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Driven {
    pub(crate) connector: String,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) refresh_mhz: u32,
    /// `Explicit`, or `Implicit` after the retry.
    pub(crate) modifiers: String,
}

impl Driven {
    /// `DP-2 3840x2160@143.998`.
    pub(crate) fn named(&self) -> String {
        format!(
            "{} {}x{}@{}.{:03}",
            self.connector,
            self.width,
            self.height,
            self.refresh_mhz / 1000,
            self.refresh_mhz % 1000
        )
    }
}

/// The monitor a connected head shows, as `--tty-check` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) connector: String,
    pub(crate) make: String,
    pub(crate) model: String,
    /// Whether its EDID names a serial (the report does not print it).
    pub(crate) has_serial: bool,
    /// The `[[output]]` of `outputs.toml` that applies to it, from 1; `None` for none.
    pub(crate) profile: Option<usize>,
}

/// The head events of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeadEvents {
    pub(crate) driven: Vec<Driven>,
    /// The connectors asked for again with implicit modifiers.
    pub(crate) implicit_retries: Vec<String>,
    pub(crate) turned_off: Vec<String>,
    /// The lines of heads KMS refused for good, or that could not be driven as wanted.
    pub(crate) refused: Vec<String>,
    pub(crate) identities: Vec<Identity>,
}

/// A field's value without the quotes the log puts around a string's.
fn unquoted<'a>(event: &LogEvent<'a>, key: &str) -> Option<&'a str> {
    event.field(key).map(|v| v.trim_matches('"'))
}

/// A number field's value.
fn number<T: FromStr>(event: &LogEvent<'_>, key: &str) -> Option<T> {
    unquoted(event, key).and_then(|v| v.parse().ok())
}

/// The head events among `events`.
pub(crate) fn head_events(events: &[LogEvent<'_>]) -> HeadEvents {
    let mut heads = HeadEvents::default();
    for event in events {
        let connector = || unquoted(event, "connector").unwrap_or("?").to_owned();
        if event.logged_in(OUTPUTS) && event.says(DRIVEN) {
            heads.driven.push(Driven {
                connector: connector(),
                width: number(event, "width").unwrap_or(0),
                height: number(event, "height").unwrap_or(0),
                refresh_mhz: number(event, "refresh_mhz").unwrap_or(0),
                modifiers: unquoted(event, "modifiers").unwrap_or("?").to_owned(),
            });
        } else if event.logged_in(OUTPUTS) && event.says(IMPLICIT_RETRY) {
            heads.implicit_retries.push(connector());
        } else if event.logged_in(OUTPUTS) && event.says(TURNED_OFF) {
            heads.turned_off.push(connector());
        } else if is_refusal(event) {
            heads.refused.push(event.line.to_owned());
        } else if event.logged_in(START) && event.says(IDENTIFIED) {
            heads.identities.push(Identity {
                connector: connector(),
                make: unquoted(event, "make").unwrap_or("").to_owned(),
                model: unquoted(event, "model").unwrap_or("").to_owned(),
                has_serial: unquoted(event, "serial").is_some_and(|s| !s.is_empty()),
                profile: unquoted(event, "profile").and_then(|p| p.parse().ok()),
            });
        }
    }
    heads
}

/// Whether `event` tells of a head KMS refused for good, or of heads not driven as wanted.
fn is_refusal(event: &LogEvent<'_>) -> bool {
    (event.logged_in(OUTPUTS) && (event.says(ROLLED_BACK) || event.says(OFF_FOR_GOOD)))
        || (event.logged_in(TTY) && (event.says(STAYS_OFF) || event.says(NOT_AS_WANTED)))
}

/// For each of `events`, whether the next outcome of the head it names is that kokewm drove
/// it: its connector's next "head driven" comes before a refusal of it (a rollback, or a
/// rollback that left it off). The retry with implicit modifiers that succeeded is so.
pub(crate) fn before_the_head_driven(events: &[LogEvent<'_>]) -> Vec<bool> {
    let mut driven_next: Vec<(&str, bool)> = Vec::new();
    let mut before = vec![false; events.len()];
    for (i, event) in events.iter().enumerate().rev() {
        let Some(connector) = unquoted(event, "connector") else {
            continue;
        };
        before[i] = driven_next
            .iter()
            .any(|&(c, driven)| c == connector && driven);
        let outcome = if event.logged_in(OUTPUTS) && event.says(DRIVEN) {
            Some(true)
        } else if event.logged_in(OUTPUTS)
            && event.level >= Level::Warn
            && (event.says(ROLLED_BACK) || event.says(OFF_FOR_GOOD))
        {
            Some(false)
        } else {
            None
        };
        if let Some(driven) = outcome {
            driven_next.retain(|&(c, _)| c != connector);
            driven_next.push((connector, driven));
        }
    }
    before
}

#[cfg(test)]
mod tests {
    use super::{Driven, HeadEvents, Identity, before_the_head_driven, head_events};
    use crate::tty_report::kokewm_log::events;

    /// kokewm's line that it drove `connector` in a mode, with `modifiers`.
    fn driven(connector: &str, w: i32, h: i32, mhz: u32, modifiers: &str) -> String {
        format!(
            "2026-10-05T01:15:00.300000Z  INFO kokewm_core::app::tty::outputs: head driven \
             connector=\"{connector}\" crtc=151 width={w} height={h} refresh_mhz={mhz} \
             modifiers={modifiers}"
        )
    }

    fn implicit_retry(connector: &str) -> String {
        format!(
            "2026-10-05T01:15:00.200000Z  WARN kokewm_core::app::tty::outputs: KMS refused the \
             head; asking again with implicit modifiers connector=\"{connector}\" error=the \
             first frame failed: KMS rejected the frame"
        )
    }

    fn rolled_back(connector: &str) -> String {
        format!(
            "2026-10-05T01:15:00.400000Z  WARN kokewm_core::app::tty::outputs: KMS refused a \
             head; driving the heads as they were connector=\"{connector}\" error=the first \
             frame failed: KMS rejected the frame"
        )
    }

    fn identity(connector: &str, make: &str, model: &str, profile: &str) -> String {
        format!(
            "2026-10-05T01:15:00.100000Z  INFO kokewm_core::app::tty::start: output identity \
             connector={connector} make=\"{make}\" model=\"{model}\" serial=\"MASKED\" \
             profile={profile}"
        )
    }

    const STAYS_OFF: &str = "2026-10-05T01:15:00.500000Z  WARN kokewm_core::app::tty: the \
                             head cannot be driven; it stays off connector=521 e=KMS refused";
    const TURNED_OFF: &str = "2026-10-05T01:15:00.600000Z  INFO \
                              kokewm_core::app::tty::outputs: head turned off \
                              connector=\"DP-4\"";

    #[test]
    fn the_heads_are_read_from_kokewms_lines() {
        let log = [
            identity("DP-2", "IOC", "27M2V", "2"),
            identity("HDMI-A-2", "ONK", "HTX-22HDX", "none"),
            driven("HDMI-A-2", 1920, 1080, 60_000, "Explicit"),
            implicit_retry("DP-2"),
            driven("DP-2", 3840, 2160, 143_998, "Implicit"),
            rolled_back("DP-4"),
            STAYS_OFF.to_owned(),
            TURNED_OFF.to_owned(),
        ]
        .join("\n");
        let heads = head_events(&events(&log));
        assert_eq!(
            heads,
            HeadEvents {
                driven: vec![
                    Driven {
                        connector: "HDMI-A-2".into(),
                        width: 1920,
                        height: 1080,
                        refresh_mhz: 60_000,
                        modifiers: "Explicit".into(),
                    },
                    Driven {
                        connector: "DP-2".into(),
                        width: 3840,
                        height: 2160,
                        refresh_mhz: 143_998,
                        modifiers: "Implicit".into(),
                    },
                ],
                implicit_retries: vec!["DP-2".into()],
                turned_off: vec!["DP-4".into()],
                refused: vec![rolled_back("DP-4"), STAYS_OFF.to_owned()],
                identities: vec![
                    Identity {
                        connector: "DP-2".into(),
                        make: "IOC".into(),
                        model: "27M2V".into(),
                        has_serial: true,
                        profile: Some(2),
                    },
                    Identity {
                        connector: "HDMI-A-2".into(),
                        make: "ONK".into(),
                        model: "HTX-22HDX".into(),
                        has_serial: true,
                        profile: None,
                    },
                ],
            }
        );
        assert_eq!(heads.driven[1].named(), "DP-2 3840x2160@143.998");
    }

    /// The retry with implicit modifiers is the designed one only when kokewm then drove
    /// that head: not when KMS refused it again (a rollback), nor at the end of the log.
    #[test]
    fn a_retry_is_followed_by_its_heads_next_outcome() {
        let retried = |log: &[String]| {
            let joined = log.join("\n");
            let logged = events(&joined);
            let before = before_the_head_driven(&logged);
            logged
                .iter()
                .zip(before)
                .filter(|(e, _)| e.text.starts_with("KMS refused the head"))
                .map(|(_, driven)| driven)
                .collect::<Vec<bool>>()
        };
        let dp2 = |mhz| driven("DP-2", 3840, 2160, mhz, "Implicit");
        assert_eq!(retried(&[implicit_retry("DP-2"), dp2(143_998)]), [true]);
        assert_eq!(
            retried(&[
                implicit_retry("DP-2"),
                driven("DP-4", 1920, 1080, 60_000, "Explicit"),
                dp2(143_998)
            ]),
            [true],
            "another head's lines in between"
        );
        assert_eq!(
            retried(&[implicit_retry("DP-2"), rolled_back("DP-2"), dp2(60_000)]),
            [false],
            "refused again: the rollback drives it as it was"
        );
        assert_eq!(
            retried(&[
                implicit_retry("DP-2"),
                driven("DP-4", 1920, 1080, 60_000, "Explicit")
            ]),
            [false],
            "another head driven"
        );
        assert_eq!(retried(&[implicit_retry("DP-2")]), [false], "at the end");
    }
}
