// SPDX-License-Identifier: GPL-3.0-or-later
//! What happened to the heads' outputs while an M2 TTY run went on (m2-plan 3.25–3.27; O3–O6),
//! from kokewm's INFO and WARN lines: the monitors powered off and on (DPMS, kokectl's
//! `output … power`), the monitors that went and came (hotplug), the outputs changed over IPC
//! (kokectl's `output … scale|hdr`), and the wakes from a suspend with how each head came
//! back.

use std::collections::BTreeMap;

use super::heads;
use super::kokewm_log::{Level, LogEvent};

/// The TTY mode, whose modules log these events.
const TTY: &str = "kokewm_core::app::tty";
const POWERED_OFF: &str = "the head is powered off";
const POWERED_ON: &str = "the head is powered on";
/// The hotplug's lines (O4): a disconnected head is named by its connector's number.
const DISCONNECTED: &str = "head disconnected";
const CONNECTED: &str = "head connected";
const CONNECTED_ANOTHER: &str = "head connected with another monitor";
/// kokectl's `output NAME scale|hdr` that kokewm carried out (O2b, O8).
const CHANGED: &str = "the output changed";
/// The wake from a suspend (O6) and each head's way back.
const WOKE: &str = "woke from a suspend";
const BACK: &str = "the head is back from the suspend";
/// The WARN of the designed retry of a head not back after a suspend: it is driven again.
pub(crate) const NOT_BACK_YET: &str = "the head is not back from the suspend; driving it again";
const GAVE_UP: &str = "the head did not come back from the suspend; leaving it as it is";
/// The WARN of the designed end of a flip pending across a suspend that never came (O6).
pub(crate) const FLIP_ABANDONED: &str =
    "the flip pending across the suspend did not complete; abandoning it";
/// The line naming a head's chain by its connector's number and its CRTC, before the head
/// is driven on that CRTC (`head driven`, which names the connector).
const FENCING: &str = "fencing";

/// A head's power.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Power {
    Off,
    On,
}

/// A monitor that went or came.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Plug {
    Gone,
    Came,
}

/// An output kokewm changed as kokectl asked (`output NAME scale|hdr`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) output: String,
    /// `--save`: the change was kept in `outputs.toml`.
    pub(crate) saved: bool,
}

/// A wake from a suspend, and how the heads came back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wake {
    /// How long the machine slept, as kokewm measured it.
    pub(crate) slept_ms: Option<u64>,
    /// The heads that came back, in order.
    pub(crate) back: Vec<Back>,
    /// The heads kokewm gave up on.
    pub(crate) gave_up: Vec<String>,
    /// The heads whose flip pending across the suspend never came and was given up.
    pub(crate) abandoned_flips: Vec<String>,
}

/// A head back from a suspend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Back {
    pub(crate) connector: String,
    /// How many times it was driven again before it was back.
    pub(crate) retries: u32,
    /// The time from the wake to it, in microseconds, if both lines have a time.
    pub(crate) after_us: Option<i64>,
}

/// The output events of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OutputEvents {
    /// Each power change of a head, in order, by its connector.
    pub(crate) power: Vec<(String, Power)>,
    /// Each monitor that went or came, in order, by its connector.
    pub(crate) plugs: Vec<(String, Plug)>,
    pub(crate) changes: Vec<Change>,
    pub(crate) wakes: Vec<Wake>,
}

/// A connector's cycles of an event and its return: how many there were, and how many of
/// them the run ended in (no return after them).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cycles {
    pub(crate) count: usize,
    pub(crate) unfinished: usize,
}

/// The output events among `events`.
pub(crate) fn output_events(events: &[LogEvent<'_>]) -> OutputEvents {
    let mut read = OutputEvents::default();
    // The connector numbers by the CRTC their chain was made on, and their names once the
    // head on that CRTC was driven.
    let mut on_crtc: BTreeMap<&str, &str> = BTreeMap::new();
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    let mut woke_at: Option<i64> = None;
    for event in events.iter().filter(|e| e.level >= Level::Info) {
        if !event.logged_in(TTY) {
            continue;
        }
        let connector = || unquoted(event, "connector").unwrap_or("?").to_owned();
        if event.says(FENCING) {
            if let (Some(id), Some(crtc)) = (event.field("connector"), event.field("crtc")) {
                on_crtc.insert(crtc, id);
            }
        } else if event.logged_in(heads::OUTPUTS) && event.says(heads::DRIVEN) {
            if let Some(id) = event.field("crtc").and_then(|crtc| on_crtc.get(crtc)) {
                names.insert(id, connector());
            }
        } else if event.says(POWERED_OFF) {
            read.power.push((connector(), Power::Off));
        } else if event.says(POWERED_ON) {
            read.power.push((connector(), Power::On));
        } else if event.says(DISCONNECTED) {
            let id = event.field("connector").unwrap_or("?");
            let name = names
                .get(id)
                .cloned()
                .unwrap_or_else(|| format!("connector {id}"));
            read.plugs.push((name, Plug::Gone));
        } else if event.says(CONNECTED) {
            read.plugs.push((connector(), Plug::Came));
        } else if event.says(CONNECTED_ANOTHER) {
            read.plugs.push((connector(), Plug::Gone));
            read.plugs.push((connector(), Plug::Came));
        } else if event.says(CHANGED) {
            read.changes.push(Change {
                output: unquoted(event, "output").unwrap_or("?").to_owned(),
                saved: event.field("save") == Some("true"),
            });
        } else if event.says(WOKE) {
            woke_at = event.micros();
            read.wakes.push(Wake {
                slept_ms: event.field("slept_ms").and_then(|v| v.parse().ok()),
                ..Wake::default()
            });
        } else if let Some(wake) = read.wakes.last_mut() {
            if event.says(BACK) {
                wake.back.push(Back {
                    connector: connector(),
                    retries: event
                        .field("retries")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0),
                    after_us: woke_at.zip(event.micros()).map(|(woke, back)| back - woke),
                });
            } else if event.says(GAVE_UP) {
                wake.gave_up.push(connector());
            } else if event.says(FLIP_ABANDONED) {
                wake.abandoned_flips.push(connector());
            }
        }
    }
    read
}

/// A field's value without the quotes the log puts around a string's.
fn unquoted<'a>(event: &LogEvent<'a>, key: &str) -> Option<&'a str> {
    event.field(key).map(|v| v.trim_matches('"'))
}

/// For each of `events`, whether the head it names is back from the suspend before kokewm
/// gives up on it: its connector's next wake outcome is that it is back. The retries that
/// brought a head back are so.
pub(crate) fn before_the_head_back(events: &[LogEvent<'_>]) -> Vec<bool> {
    // Each connector's next wake outcome, from the end: whether it is back.
    let mut back_next: BTreeMap<&str, bool> = BTreeMap::new();
    let mut before = vec![false; events.len()];
    for (i, event) in events.iter().enumerate().rev() {
        if !event.logged_in(TTY) {
            continue;
        }
        let Some(connector) = unquoted(event, "connector") else {
            continue;
        };
        before[i] = back_next.get(connector).copied().unwrap_or(false);
        if event.says(BACK) {
            back_next.insert(connector, true);
        } else if event.says(GAVE_UP) {
            back_next.insert(connector, false);
        }
    }
    before
}

impl OutputEvents {
    /// The power-offs of `connector`, each a cycle that its power-on ends.
    pub(crate) fn power_cycles(&self, connector: &str) -> Cycles {
        cycles(
            self.power
                .iter()
                .filter(|(c, _)| c == connector)
                .map(|&(_, power)| power == Power::Off),
        )
    }

    /// The times the monitor of `connector` went, each a cycle that its return ends.
    pub(crate) fn plug_cycles(&self, connector: &str) -> Cycles {
        cycles(
            self.plugs
                .iter()
                .filter(|(c, _)| c == connector)
                .map(|&(_, plug)| plug == Plug::Gone),
        )
    }

    /// How many times kokewm changed `output` as kokectl asked.
    pub(crate) fn changes_of(&self, output: &str) -> usize {
        self.changes.iter().filter(|c| c.output == output).count()
    }
}

/// The cycles of `starts` (whether each event starts a cycle or ends one), in order: a start
/// opens a cycle that the next end closes.
fn cycles(starts: impl Iterator<Item = bool>) -> Cycles {
    let mut c = Cycles::default();
    let mut open = false;
    for start in starts {
        if start && !open {
            c.count += 1;
        }
        open = start;
    }
    c.unfinished = usize::from(open);
    c
}

#[cfg(test)]
mod tests {
    use super::{Back, Change, Cycles, Plug, Power, Wake, before_the_head_back, output_events};
    use crate::tty_report::kokewm_log::events;

    /// kokewm's start on two heads, which names each head's connector number with its CRTC
    /// (`fencing`) and then the head on that CRTC (`head driven`).
    const START: &str = "\
2026-10-05T01:15:00.200100Z  INFO kokewm_core::app::tty: fencing connector=521 crtc=151 \
supported=true
2026-10-05T01:15:00.300100Z  INFO kokewm_core::app::tty::outputs: head driven \
connector=\"DP-2\" crtc=151 width=3840 height=2160 refresh_mhz=60000 modifiers=Explicit
2026-10-05T01:15:00.400100Z  INFO kokewm_core::app::tty: fencing connector=535 crtc=222 \
supported=true
2026-10-05T01:15:00.500100Z  INFO kokewm_core::app::tty::outputs: head driven \
connector=\"DP-4\" crtc=222 width=1920 height=1080 refresh_mhz=60000 modifiers=Explicit
";

    fn of(middle: &str) -> super::OutputEvents {
        output_events(&events(&format!("{START}{middle}")))
    }

    /// kokectl's `output '*' power off` and `on`, then DP-2 alone: each head's power, in
    /// order, by the connector its lines name.
    #[test]
    fn the_power_of_each_head_is_read_in_order() {
        let read = of("\
2026-10-05T01:16:00.000000Z  INFO kokewm_core::app::tty::power: the head is powered off \
connector=DP-2
2026-10-05T01:16:00.010000Z  INFO kokewm_core::app::tty::power: the head is powered off \
connector=DP-4
2026-10-05T01:16:00.020000Z  INFO kokewm_core::app::tty::changes: the outputs' power changed \
outputs=All power=Off
2026-10-05T01:16:05.000000Z  INFO kokewm_core::app::tty::power: the head is powered on \
connector=DP-2
2026-10-05T01:16:05.010000Z  INFO kokewm_core::app::tty::power: the head is powered on \
connector=DP-4
2026-10-05T01:16:20.000000Z  INFO kokewm_core::app::tty::power: the head is powered off \
connector=DP-2
");
        assert_eq!(
            read.power,
            [
                ("DP-2".to_owned(), Power::Off),
                ("DP-4".to_owned(), Power::Off),
                ("DP-2".to_owned(), Power::On),
                ("DP-4".to_owned(), Power::On),
                ("DP-2".to_owned(), Power::Off),
            ]
        );
        assert_eq!(
            read.power_cycles("DP-2"),
            Cycles {
                count: 2,
                unfinished: 1
            }
        );
        assert_eq!(
            read.power_cycles("DP-4"),
            Cycles {
                count: 1,
                unfinished: 0
            }
        );
        assert_eq!(read.power_cycles("HDMI-A-2"), Cycles::default());
    }

    /// A disconnected head is named by its connector's number, which the start paired with
    /// the head through its CRTC; a connected one by its name. A monitor swapped on the same
    /// connector went and came.
    #[test]
    fn the_monitors_that_went_and_came_are_named_by_their_connector() {
        let read = of("\
2026-10-05T01:16:00.000000Z  INFO kokewm_core::app::tty::hotplug: head disconnected \
connector=535
2026-10-05T01:16:00.100000Z  INFO kokewm_core::app::tty::outputs: head turned off \
connector=\"DP-4\"
2026-10-05T01:16:10.000000Z  INFO kokewm_core::app::tty::hotplug: head connected \
connector=DP-4 make=GSM model=\"LG FHD\"
2026-10-05T01:16:20.000000Z  INFO kokewm_core::app::tty::hotplug: head disconnected \
connector=535
2026-10-05T01:16:30.000000Z  INFO kokewm_core::app::tty::hotplug: head connected with \
another monitor connector=DP-2 make=IOC model=27M2V
2026-10-05T01:16:40.000000Z  INFO kokewm_core::app::tty::hotplug: head disconnected \
connector=999
");
        assert_eq!(
            read.plugs,
            [
                ("DP-4".to_owned(), Plug::Gone),
                ("DP-4".to_owned(), Plug::Came),
                ("DP-4".to_owned(), Plug::Gone),
                ("DP-2".to_owned(), Plug::Gone),
                ("DP-2".to_owned(), Plug::Came),
                ("connector 999".to_owned(), Plug::Gone),
            ]
        );
        assert_eq!(
            read.plug_cycles("DP-4"),
            Cycles {
                count: 2,
                unfinished: 1
            }
        );
        assert_eq!(
            read.plug_cycles("DP-2"),
            Cycles {
                count: 1,
                unfinished: 0
            }
        );
    }

    #[test]
    fn the_outputs_changed_over_ipc_are_read() {
        let read = of("\
2026-10-05T01:16:00.000000Z  INFO kokewm_core::app::tty::changes: the output changed \
output=DP-2 save=false
2026-10-05T01:16:04.000000Z  INFO kokewm_core::app::tty::changes: the output changed \
output=DP-2 save=true
2026-10-05T01:16:08.000000Z  INFO kokewm_core::app::tty::changes: the output changed \
output=DP-4 save=false
");
        assert_eq!(
            read.changes,
            [
                Change {
                    output: "DP-2".to_owned(),
                    saved: false
                },
                Change {
                    output: "DP-2".to_owned(),
                    saved: true
                },
                Change {
                    output: "DP-4".to_owned(),
                    saved: false
                },
            ]
        );
        assert_eq!((read.changes_of("DP-2"), read.changes_of("DP-4")), (2, 1));
    }

    /// Each wake, with the heads that came back (after how many retries, how long after the
    /// wake), those kokewm gave up on, and the flips it abandoned.
    #[test]
    fn each_wake_tells_how_the_heads_came_back() {
        let read = of("\
2026-10-05T01:17:00.000000Z  INFO kokewm_core::app::tty::wake: woke from a suspend \
slept_ms=20345
2026-10-05T01:17:00.050000Z  WARN kokewm_core::app::tty::wake: the flip pending across the \
suspend did not complete; abandoning it connector=DP-2 point=812
2026-10-05T01:17:00.120000Z  INFO kokewm_core::app::tty::wake: the head is back from the \
suspend connector=DP-4 retries=0
2026-10-05T01:17:00.200000Z  WARN kokewm_core::app::tty::wake: the head is not back from the \
suspend; driving it again connector=DP-2 link_good=Some(false) mode=None retry=1 in_ms=250
2026-10-05T01:17:00.600000Z  INFO kokewm_core::app::tty::wake: the head is back from the \
suspend connector=DP-2 retries=1
2026-10-05T01:18:00.000000Z  INFO kokewm_core::app::tty::wake: woke from a suspend \
slept_ms=19998
2026-10-05T01:18:02.000000Z  WARN kokewm_core::app::tty::wake: the head did not come back \
from the suspend; leaving it as it is connector=DP-4 link_good=Some(false) mode=None
");
        assert_eq!(
            read.wakes,
            [
                Wake {
                    slept_ms: Some(20345),
                    back: vec![
                        Back {
                            connector: "DP-4".to_owned(),
                            retries: 0,
                            after_us: Some(120_000)
                        },
                        Back {
                            connector: "DP-2".to_owned(),
                            retries: 1,
                            after_us: Some(600_000)
                        },
                    ],
                    gave_up: vec![],
                    abandoned_flips: vec!["DP-2".to_owned()],
                },
                Wake {
                    slept_ms: Some(19998),
                    back: vec![],
                    gave_up: vec!["DP-4".to_owned()],
                    abandoned_flips: vec![],
                },
            ]
        );
    }

    /// The retry of a head not back is where it belongs when that head is then back, not
    /// when kokewm gives up on it or the run ends first.
    #[test]
    fn a_retry_is_before_the_head_back_only_when_that_head_comes_back() {
        let log = "\
2026-10-05T01:17:00.000000Z  INFO kokewm_core::app::tty::wake: woke from a suspend \
slept_ms=20345
2026-10-05T01:17:00.200000Z  WARN kokewm_core::app::tty::wake: the head is not back from the \
suspend; driving it again connector=DP-2 retry=1 in_ms=250
2026-10-05T01:17:00.300000Z  WARN kokewm_core::app::tty::wake: the head is not back from the \
suspend; driving it again connector=DP-4 retry=1 in_ms=250
2026-10-05T01:17:00.600000Z  INFO kokewm_core::app::tty::wake: the head is back from the \
suspend connector=DP-2 retries=1
2026-10-05T01:17:02.000000Z  WARN kokewm_core::app::tty::wake: the head did not come back \
from the suspend; leaving it as it is connector=DP-4
2026-10-05T01:18:00.000000Z  WARN kokewm_core::app::tty::wake: the head is not back from the \
suspend; driving it again connector=DP-2 retry=1 in_ms=250
";
        assert_eq!(
            before_the_head_back(&events(log)),
            [false, true, false, false, false, false]
        );
    }
}
