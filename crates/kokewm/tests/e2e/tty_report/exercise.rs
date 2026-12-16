// SPDX-License-Identifier: GPL-3.0-or-later
//! What an S6 run exercises beyond what every run of an M2 session is checked for (m2-plan
//! 2.1 (3), (6), (7), 7.5, 7.6): the wakes from a suspend, the power cycles of DPMS, the
//! monitors that went and came, the churn of the outputs' scales with the census before and
//! after it, DP-2's HDR as kokectl switches it (and refuses it at 144 Hz), the input method's
//! restart, and the policy host killed and back; and the kokectl commands the run's text had
//! the user type, as `kokectl.log` keeps them.

use super::census::{self, KEPT_BY_A_SCALE_CHURN};
use super::color::{self, Restore, Switch};
use super::kokectl_log::{self, REFUSED, USAGE};
use super::kokewm_log::LogEvent;
use super::latency::spread;
use super::output_events::{Cycles, OutputEvents};
use super::run_dir::RunFiles;
use super::services::{INPUT_METHOD, POLICY_HOST, ServiceEvent, ServiceEvents};
use super::{Report, listed};

/// What a run exercises beyond the session's checks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Exercise {
    /// Nothing more.
    None,
    /// At least this many wakes from a suspend, after each of which every head came back
    /// (s6-suspend).
    Wakes(usize),
    /// Each connector powered off at least so many times, each time powered on again, and no
    /// monitor taken for gone meanwhile (a DP monitor's deep sleep is no unplug; s6-dpms).
    Power(&'static [(&'static str, usize)]),
    /// The monitor of each connector of `gone` went at least so many times and came back
    /// each time (a cable unplugged), and those of `kept` neither went nor came as another
    /// monitor (their power buttons and power cycles flap them for a few seconds at most;
    /// s6-hotplug).
    Hotplug {
        gone: &'static [(&'static str, usize)],
        kept: &'static [&'static str],
    },
    /// Each output's scale changed at least so many times by kokectl, and the census after
    /// the churn the same as before it in the kinds a churn must keep (s6-scale).
    ScaleChurn(&'static [(&'static str, usize)]),
    /// fcitx5 started, restarted by `kokectl ime restart`, and back after each restart
    /// (s6-ime).
    InputMethod,
    /// The policy host started and said hello, killed by the user (by its pid file) and back
    /// each time, with a hello for each start (s6-policy).
    Policy,
}

/// What an M2 run asks of DP-2's HDR (s6-dpms, s6-hdr): the state it starts in, kokectl's
/// commands about it with their outcomes, the switches they make, and the guard's restore at
/// the exit.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HdrSteps {
    /// DP-2 shows HDR from the start (`hdr = true` in `outputs.toml`): a connector color line
    /// of HDR10 comes before the first switch.
    pub(crate) from_the_start: bool,
    /// The kokectl commands typed, each with the exit code it must end with and a text its
    /// answer must hold (`hdr on` at 144 Hz is refused by the rule of `hdr_max_refresh_hz`).
    pub(crate) kokectl: &'static [(&'static str, u8, &'static str)],
    /// The switches those commands make, in order.
    pub(crate) switches: &'static [Switch],
    pub(crate) restore: &'static [Restore],
}

/// The answer kokeWM gives when HDR is asked above the refresh it is driven up to (m2-plan
/// 3.24, O8): it names the rule.
pub(crate) const HDR_RULE: &str = "hdr_max_refresh_hz";

/// kokectl's exit code when kokeWM could not be reached or did not answer.
const UNREACHED: u8 = 3;

impl Report {
    /// The checks of what the run exercises (`exercise`) on the run's `heads`, from kokewm's
    /// output and service events and the run's files.
    pub(super) fn check_exercise(
        &mut self,
        exercise: Exercise,
        heads: &[&str],
        outputs: &OutputEvents,
        services: &ServiceEvents,
        files: &RunFiles,
    ) {
        match exercise {
            Exercise::None => {}
            Exercise::Wakes(at_least) => self.check_wakes(at_least, heads, outputs),
            Exercise::Power(cycles) => {
                let ends = (", each powered on again", "not powered on again");
                self.require_cycles("power cycles", cycles, ends, |head| {
                    outputs.power_cycles(head)
                });
                let gone: Vec<&str> = outputs
                    .plugs
                    .iter()
                    .map(|(head, _)| head.as_str())
                    .collect();
                self.require(
                    gone.is_empty(),
                    format!("monitors gone while powered off: {}", listed(gone)),
                );
            }
            Exercise::Hotplug { gone, kept } => {
                self.require_cycles("monitors gone and back", gone, ("", "not back"), |head| {
                    outputs.plug_cycles(head)
                });
                let moved: Vec<String> = kept
                    .iter()
                    .map(|head| (head, outputs.plug_cycles(head).count))
                    .filter(|&(_, count)| count > 0)
                    .map(|(head, count)| format!("{head} gone {count} times"))
                    .collect();
                self.require(
                    moved.is_empty(),
                    format!(
                        "monitors kept through their power cycles: {}",
                        if moved.is_empty() {
                            listed(kept.iter())
                        } else {
                            moved.join(", ")
                        }
                    ),
                );
                let kernel = files
                    .hotplug_log
                    .as_deref()
                    .map(|log| log.lines().filter(|l| *l == "HOTPLUG=1").count());
                self.note(format!(
                    "the kernel's hotplug events (hotplug.log): {}",
                    kernel.map_or("no hotplug.log".to_owned(), |n| n.to_string())
                ));
            }
            Exercise::ScaleChurn(changes) => self.check_scale_churn(changes, outputs, files),
            Exercise::InputMethod => {
                let events = services.of(INPUT_METHOD);
                let count = |what| events.iter().filter(|&&e| e == what).count();
                let (started, restarts) = (
                    count(ServiceEvent::Started),
                    count(ServiceEvent::RestartAsked),
                );
                self.require(
                    started > 0 && restarts > 0 && services.came_back_each_time(INPUT_METHOD),
                    format!(
                        "the input method: started {started} times, {restarts} restarts asked \
                         over IPC, {}",
                        back_or_not(services.came_back_each_time(INPUT_METHOD))
                    ),
                );
            }
            Exercise::Policy => {
                let events = services.of(POLICY_HOST);
                let started = events
                    .iter()
                    .filter(|&&e| e == ServiceEvent::Started)
                    .count();
                let host = &services.policy_host;
                let back = services.came_back_each_time(POLICY_HOST);
                self.require(
                    started > 0 && host.hellos >= started && host.process_exits > 0 && back,
                    format!(
                        "the policy host: started {started} times, {} hellos, {} killed, {}",
                        host.hellos,
                        host.process_exits,
                        back_or_not(back)
                    ),
                );
                self.note(format!(
                    "the policy's requests FloatingPolicy answered in the host's stead: {}; \
                     FloatingPolicy began to decide in its stead {} times; late answers \
                     (dropped): {}; handovers to and from FloatingPolicy: {}; key bindings \
                     kokeWM refused: {}",
                    host.missed,
                    host.stead,
                    host.late_answers,
                    host.handovers,
                    host.refused_bindings
                ));
            }
        }
    }

    /// At least `at_least` wakes, after each of which every one of `heads` came back.
    fn check_wakes(&mut self, at_least: usize, heads: &[&str], outputs: &OutputEvents) {
        let not_back: Vec<String> = outputs
            .wakes
            .iter()
            .enumerate()
            .flat_map(|(i, wake)| {
                heads
                    .iter()
                    .filter(|head| !wake.back.iter().any(|b| b.connector == **head))
                    .map(move |head| format!("{head} not back after wake {}", i + 1))
            })
            .collect();
        let mut text = format!(
            "wakes from a suspend: {} (at least {at_least})",
            outputs.wakes.len()
        );
        if not_back.is_empty() {
            text += ", every head back after each";
        } else {
            text += &format!("; {}", not_back.join(", "));
        }
        self.require(outputs.wakes.len() >= at_least && not_back.is_empty(), text);
        let latest_back: Vec<f64> = outputs
            .wakes
            .iter()
            .filter_map(|wake| wake.back.iter().filter_map(|b| b.after_us).max())
            .map(|us| us as f64 / 1000.0)
            .collect();
        if let Some(spread) = spread(&latest_back) {
            self.note(format!("the heads back after a wake: {spread}"));
        }
        let retries: u32 = outputs
            .wakes
            .iter()
            .flat_map(|w| &w.back)
            .map(|b| b.retries)
            .sum();
        let abandoned: usize = outputs.wakes.iter().map(|w| w.abandoned_flips.len()).sum();
        self.note(format!(
            "heads driven again after a wake: {retries}; flips pending across a suspend that \
             were abandoned: {abandoned}"
        ));
    }

    /// Each `(head, at least)` of `wanted` with at least so many `cycles` of it, every one of
    /// them ended: `ends` says so of them all, and what one that did not end lacks.
    fn require_cycles(
        &mut self,
        what: &str,
        wanted: &[(&str, usize)],
        (ended, unended): (&str, &str),
        cycles: impl Fn(&str) -> Cycles,
    ) {
        let mut counted = Vec::new();
        let mut open = Vec::new();
        let mut enough = true;
        for &(head, at_least) in wanted {
            let c = cycles(head);
            counted.push(format!("{head} {} (at least {at_least})", c.count));
            enough &= c.count >= at_least;
            if c.unfinished > 0 {
                open.push(format!("{head}: {} {unended}", c.unfinished));
            }
        }
        let mut text = format!("{what}: {}", counted.join(", "));
        if open.is_empty() {
            text += ended;
        } else {
            text += &format!("; {}", open.join(", "));
        }
        self.require(enough && open.is_empty(), text);
    }

    /// Each `(output, at least)` of `wanted` changed so many times, and the census after the
    /// churn as before it in the kinds a churn must keep.
    fn check_scale_churn(
        &mut self,
        wanted: &[(&str, usize)],
        outputs: &OutputEvents,
        files: &RunFiles,
    ) {
        let counted: Vec<String> = wanted
            .iter()
            .map(|&(output, at_least)| {
                format!(
                    "{output} {} (at least {at_least})",
                    outputs.changes_of(output)
                )
            })
            .collect();
        self.require(
            wanted
                .iter()
                .all(|&(output, at_least)| outputs.changes_of(output) >= at_least),
            format!("scale changes: {}", counted.join(", ")),
        );
        let [Some(before), Some(after)] = &files.census else {
            return self.require(
                false,
                "census before and after the churn: no census-before.txt and \
                 census-after.txt (scale.sh takes them)"
                    .to_owned(),
            );
        };
        let (before, after) = match (census::parse(before), census::parse(after)) {
            (Ok(before), Ok(after)) => (before, after),
            (Err(e), _) | (_, Err(e)) => {
                return self.require(false, format!("census before and after the churn: {e}"));
            }
        };
        let (kept, others): (Vec<_>, Vec<_>) = census::changes(&before, &after)
            .into_iter()
            .partition(|change| KEPT_BY_A_SCALE_CHURN.contains(&change.name.as_str()));
        self.require(
            kept.is_empty(),
            format!(
                "census after the churn as before it: {}",
                if kept.is_empty() {
                    KEPT_BY_A_SCALE_CHURN.join(", ")
                } else {
                    listed(kept.iter().map(census::KindChange::named))
                }
            ),
        );
        if !others.is_empty() {
            self.note(format!(
                "census kinds the churn changed (caches may keep the other scales' textures a \
                 while): {}",
                listed(others.iter().map(census::KindChange::named))
            ));
        }
    }

    /// The checks of DP-2's HDR in an M2 run (`steps`): the state it starts in, the switches
    /// and the guard's restore at the exit. (kokectl's commands: [`Self::check_kokectl`].)
    pub(super) fn check_hdr_steps(&mut self, steps: &HdrSteps, events: &[LogEvent<'_>]) {
        let first_switch = events
            .iter()
            .position(|e| {
                e.logged_in(color::HDR)
                    && (e.says(color::SWITCH_STARTED) || e.says(color::SWITCH_DONE))
            })
            .unwrap_or(events.len());
        let hdr_at_start = events[..first_switch]
            .iter()
            .any(|e| e.says("connector color") && color::shown(e) == Some(color::Shown::Hdr));
        let shown = |hdr: bool| if hdr { "HDR" } else { "SDR" };
        let mut text = format!("DP-2 shows {} from the start", shown(hdr_at_start));
        if hdr_at_start != steps.from_the_start {
            text += &format!(
                " (expected {} from outputs.toml)",
                shown(steps.from_the_start)
            );
        }
        self.require(hdr_at_start == steps.from_the_start, text);
        let color = color::color_events(events);
        self.require(
            color.switches == steps.switches,
            format!(
                "HDR switches: {} (expected {})",
                listed(color.switches.iter()),
                listed(steps.switches.iter())
            ),
        );
        self.require(
            color.restores == steps.restore,
            format!(
                "color restore at the exit: {} (expected {})",
                listed(color.restores.iter()),
                listed(steps.restore.iter())
            ),
        );
    }

    /// The kokectl commands of an S6 run (`kokectl.log`): each of `steps`' with the exit code
    /// and answer it expects; of the others, none refused or unanswered (typing errors are a
    /// note).
    pub(super) fn check_kokectl(&mut self, files: &RunFiles, steps: Option<&HdrSteps>) {
        let expected = steps.map_or(&[][..], |s| s.kokectl);
        let Some(log) = &files.kokectl_log else {
            if !expected.is_empty() {
                self.require(false, "kokectl.log: none".to_owned());
            }
            return;
        };
        let commands = kokectl_log::commands(log);
        for &(args, exit, answer) in expected {
            let typed = commands.iter().rfind(|c| c.args == args);
            let mut wanted = format!("expected {exit}");
            if !answer.is_empty() {
                wanted += &format!(", the answer naming {answer}");
            }
            let text = match typed {
                None => format!("kokectl {args}: not typed ({wanted})"),
                Some(c) => format!(
                    "kokectl {args}: exit {} ({wanted})",
                    c.exit.map_or("?".to_owned(), |e| e.to_string())
                ),
            };
            self.require(
                typed.is_some_and(|c| {
                    c.exit == Some(exit)
                        && (answer.is_empty() || c.answer.iter().any(|line| line.contains(answer)))
                }),
                text,
            );
        }
        let others = || {
            commands
                .iter()
                .filter(|c| !expected.iter().any(|&(args, ..)| c.args == args))
        };
        let refused = others().filter(|c| c.exit == Some(REFUSED)).count();
        let unanswered = others()
            .filter(|c| c.exit.is_none_or(|e| e == UNREACHED || e > USAGE))
            .count();
        let mut text = format!("kokectl commands: {}", commands.len());
        if refused + unanswered == 0 {
            text += ", none refused or unanswered";
        } else {
            text += &format!(", {refused} refused, {unanswered} unanswered");
        }
        self.require_with(
            refused + unanswered == 0,
            text,
            others()
                .filter(|c| c.exit != Some(0) && c.exit != Some(USAGE))
                .map(|c| {
                    format!(
                        "{} exit={} kokectl {}: {}",
                        c.time,
                        c.exit.map_or("?".to_owned(), |e| e.to_string()),
                        c.args,
                        c.answer.join(" ")
                    )
                }),
        );
        let typos = commands.iter().filter(|c| c.exit == Some(USAGE)).count();
        if typos > 0 {
            self.note(format!(
                "kokectl commands it did not take (typing errors): {typos}"
            ));
        }
    }
}

/// `back after each`, or that it was not.
fn back_or_not(back: bool) -> &'static str {
    if back {
        "back after each"
    } else {
        "NOT back after each"
    }
}

#[cfg(test)]
mod tests {
    use crate::tty_report::Report;
    use crate::tty_report::run_dir::RunFiles;
    use crate::tty_report::tests::{desk_heads, failures, m2, m2_log, m2_stats};

    /// The lines of `n` wakes from a suspend, each head back after it.
    fn wakes(n: u32) -> Vec<String> {
        (1..=n)
            .flat_map(|n| {
                let minute = 10 + n;
                let mut lines = vec![format!(
                    "2026-10-05T01:{minute}:00.000000Z  INFO kokewm_core::app::tty::wake: woke \
                     from a suspend slept_ms=20{n}00"
                )];
                lines.extend(["HDMI-A-2", "DP-2", "DP-4"].map(|head| {
                    format!(
                        "2026-10-05T01:{minute}:00.200000Z  INFO kokewm_core::app::tty::wake: the \
                         head is back from the suspend connector={head} retries=0"
                    )
                }));
                lines
            })
            .collect()
    }

    /// The files of a clean S6 run `run` whose kokewm logged `middle` after its start, DP-2 at
    /// `dp2_mhz`, with `kokectl` as its kokectl.log.
    fn s6(run: &str, dp2_mhz: u32, middle: &[String], kokectl: Option<&str>) -> RunFiles {
        let heads = desk_heads(dp2_mhz);
        RunFiles {
            kokewm_log: Some(m2_log(&heads, middle)),
            stats: Some(m2_stats(&heads.map(|(name, ..)| name), 0)),
            kokectl_log: kokectl.map(str::to_owned),
            ..m2(run, dp2_mhz, 0)
        }
    }

    /// s6-vt-auto: kokewm's own ten round trips, each resume's census unchanged, and how long
    /// each resume took from the seat's activation to the slowest head's first flip.
    #[test]
    fn s6_vt_auto_makes_ten_round_trips_and_notes_their_latency() {
        let trips: Vec<String> = (1..=10)
            .flat_map(|n| {
                let minute = 10 + n;
                [
                    format!(
                        "2026-10-05T01:{minute}:20.000000Z  INFO kokewm_core::app::tty: \
                         switching to VT vt=2 n={n}"
                    ),
                    format!(
                        "2026-10-05T01:{minute}:20.002000Z  INFO kokewm_core::app::tty: session \
                         paused n={n}"
                    ),
                    format!(
                        "2026-10-05T01:{minute}:25.000000Z DEBUG \
                         backend_session{{type=\"libseat\"}}: \
                         smithay::backend::session::libseat: Enable callback called"
                    ),
                    format!(
                        "2026-10-05T01:{minute}:25.100000Z  INFO kokewm_core::app::tty: session \
                         activated n={n}"
                    ),
                    format!(
                        "2026-10-05T01:{minute}:27.100000Z  INFO kokewm_core::app::tty: census \
                         after resume n={n} changes=[] color_changed=false"
                    ),
                ]
            })
            .collect();
        let heads = desk_heads(143_998);
        let files = RunFiles {
            kokewm_log: Some(m2_log(&heads, &trips)),
            stats: Some(m2_stats(&heads.map(|(name, ..)| name), 10)),
            ..m2("s6-vt-auto", 143_998, 0)
        };
        let report = Report::of(&files).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        for expected in [
            "  ok    round trips: 10 VT switches, 10 pauses, 10 resumes (expected 10 each)\n",
            "  ok    census after resume: [], [], [], [], [], [], [], [], [], []\n",
            "  note  resume latency (the seat's activation to the slowest head's first flip): 10: \
             min 110.0 ms, p50 110.0 ms, max 110.0 ms\n",
            "        resume 1: 110.0 ms (activation 100.0 ms; first flips DP-2 10.0 ms, DP-4 10.0 \
             ms, HDMI-A-2 10.0 ms)\n",
        ] {
            assert!(text.contains(expected), "{expected:?} in\n{text}");
        }
    }

    #[test]
    fn s6_suspend_needs_ten_wakes_with_every_head_back() {
        let report = Report::of(&s6("s6-suspend", 143_998, &wakes(10), None)).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(
            text.contains(
                "  ok    wakes from a suspend: 10 (at least 10), every head back after each\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("  note  the heads back after a wake: 10: min 200.0 ms"),
            "{text}"
        );
        let report = Report::of(&s6("s6-suspend", 143_998, &wakes(9), None)).unwrap();
        assert_eq!(
            failures(&report),
            ["  FAIL  wakes from a suspend: 9 (at least 10), every head back after each"]
        );
        let mut gave_up = wakes(10);
        gave_up[3] = "2026-10-05T01:11:02.000000Z  WARN kokewm_core::app::tty::wake: the head \
                      did not come back from the suspend; leaving it as it is connector=DP-4"
            .to_owned();
        let report = Report::of(&s6("s6-suspend", 143_998, &gave_up, None)).unwrap();
        assert!(
            failures(&report).iter().any(|f| f
                .contains("wakes from a suspend: 10 (at least 10); DP-4 not back after wake 1")),
            "{report}"
        );
    }

    /// The power-offs of every head and of DP-2 alone, each with its power-on, and no monitor
    /// taken for gone while it slept; DP-2 shows HDR from the start and the guard puts SDR back.
    #[test]
    fn s6_dpms_needs_each_heads_power_cycles_and_no_monitor_gone() {
        let cycle = |head: &str, n: u32| {
            [
                format!(
                    "2026-10-05T01:1{n}:00.000000Z  INFO kokewm_core::app::tty::power: the head \
                     is powered off connector={head}"
                ),
                format!(
                    "2026-10-05T01:1{n}:05.000000Z  INFO kokewm_core::app::tty::power: the head \
                     is powered on connector={head}"
                ),
            ]
        };
        let mut middle = vec![HDR_START.to_owned()];
        for n in 0..10 {
            for head in ["HDMI-A-2", "DP-2", "DP-4"] {
                middle.extend(cycle(head, n % 10));
            }
            middle.extend(cycle("DP-2", n % 10));
        }
        middle.push(RESTORED.to_owned());
        let kokectl = "2026-10-05T01:16:00.000001Z exit=0 kokectl output * power off\n";
        let report = Report::of(&s6("s6-dpms", 60_000, &middle, Some(kokectl))).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        for expected in [
            "  ok    power cycles: HDMI-A-2 10 (at least 10), DP-2 20 (at least 20), DP-4 10 (at \
             least 10), each powered on again\n",
            "  ok    monitors gone while powered off: none\n",
            "  ok    DP-2 shows HDR from the start\n",
            "  ok    color restore at the exit: ok (expected ok)\n",
        ] {
            assert!(text.contains(expected), "{expected:?} in\n{text}");
        }
        let mut gone = middle.clone();
        gone.insert(
            3,
            "2026-10-05T01:10:01.000000Z  INFO kokewm_core::app::tty::hotplug: head \
             disconnected connector=535"
                .to_owned(),
        );
        let report = Report::of(&s6("s6-dpms", 60_000, &gone, Some(kokectl))).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|f| f.contains("monitors gone while powered off: DP-4")),
            "{report}"
        );
        let unfinished = &middle[..middle.len() - 2];
        let report = Report::of(&s6("s6-dpms", 60_000, unfinished, Some(kokectl))).unwrap();
        assert!(
            failures(&report).iter().any(
                |f| f.contains("DP-2 20 (at least 20)") && f.contains("1 not powered on again")
            ),
            "{report}"
        );
    }

    /// s6-hotplug (S6a, 2026-10-07): DP-4's power button keeps its monitor connected (or
    /// flaps it for under a second) and the AV amplifier's power cycles flap HDMI-A-2 for
    /// about 2 s: neither moves a window. One cable unplug makes DP-4 go and come back.
    #[test]
    fn s6_hotplug_needs_the_unplug_back_and_the_flapping_monitors_kept() {
        const SAME: &str = "the head's connector reports other facts of the same monitor";
        let mut middle = vec![
            "2026-10-05T01:10:00.000000Z  INFO kokewm_core::app::tty::hotplug: head \
             disconnected connector=535"
                .to_owned(),
            "2026-10-05T01:11:00.000000Z  INFO kokewm_core::app::tty::hotplug: head \
             connected connector=DP-4 make=GSM model=X"
                .to_owned(),
        ];
        for n in 2..4 {
            middle.push(format!(
                "2026-10-05T01:1{n}:00.000000Z  INFO kokewm_core::app::tty::hotplug: {SAME} \
                 connector=HDMI-A-2 make=ONK model=HTX-22HDX"
            ));
        }
        let mut files = s6("s6-hotplug", 143_998, &middle, None);
        files.hotplug_log = Some("ACTION=change\nHOTPLUG=1\n".repeat(18));
        let report = Report::of(&files).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        for expected in [
            "  ok    monitors gone and back: DP-4 1 (at least 1)\n",
            "  ok    monitors kept through their power cycles: HDMI-A-2\n",
            "  note  the kernel's hotplug events (hotplug.log): 18\n",
        ] {
            assert!(text.contains(expected), "{expected:?} in\n{text}");
        }

        let report = Report::of(&s6("s6-hotplug", 143_998, &middle[..1], None)).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|f| f.contains("DP-4 1 (at least 1); DP-4: 1 not back")),
            "{report}"
        );
        let mut replaced = middle.clone();
        replaced.push(
            "2026-10-05T01:14:00.000000Z  INFO kokewm_core::app::tty::hotplug: head connected \
             with another monitor connector=HDMI-A-2 make=ONK model=HTX-22HDX"
                .to_owned(),
        );
        let report = Report::of(&s6("s6-hotplug", 143_998, &replaced, None)).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|f| f
                    .contains("monitors kept through their power cycles: HDMI-A-2 gone 1 times")),
            "{report}"
        );
    }

    #[test]
    fn s6_scale_needs_the_churn_and_the_kept_census() {
        let mut middle = Vec::new();
        for (output, n) in [("DP-2", 21), ("DP-4", 6)] {
            for i in 0..n {
                middle.push(format!(
                    "2026-10-05T01:16:{:02}.000000Z  INFO kokewm_core::app::tty::changes: the \
                     output changed output={output} save=false",
                    i % 60
                ));
            }
        }
        let census = "clients 6 0\nsurfaces 20 0\ntoplevels 6 0\ngpu.image.shm 4 100\n";
        let mut files = s6("s6-scale", 143_998, &middle, None);
        files.census = [
            Some(census.to_owned()),
            Some(census.replace("gpu.image.shm 4 100", "gpu.image.shm 5 120")),
        ];
        let report = Report::of(&files).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        for expected in [
            "  ok    scale changes: DP-2 21 (at least 20), DP-4 6 (at least 5)\n",
            "  ok    census after the churn as before it: clients, surfaces, toplevels, \
             tty.outputs, app.output_globals\n",
            "  note  census kinds the churn changed (caches may keep the other scales' \
             textures a while): gpu.image.shm 4 -> 5 (bytes 100 -> 120)\n",
        ] {
            assert!(text.contains(expected), "{expected:?} in\n{text}");
        }
        files.census[1] = Some(census.replace("surfaces 20", "surfaces 21"));
        let report = Report::of(&files).unwrap();
        assert!(
            failures(&report).iter().any(|f| f
                .contains("census after the churn as before it: surfaces 20 -> 21 (bytes 0 -> 0)")),
            "{report}"
        );
        files.census = [None, None];
        let report = Report::of(&files).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|f| f.contains("census-before.txt and census-after.txt")),
            "{report}"
        );
    }

    const HDR_START: &str = "2026-10-05T01:15:00.250000Z  INFO kokewm_core::backend::tty::kms: \
        connector color colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084 max_cll=1107 \
        max_fall=972\" max_bpc=10 vrr_enabled=false connector=521";
    const RESTORED: &str = "2026-10-05T01:19:59.000000Z  INFO kokewm_core::app::tty: color \
        restore ok connector=521 read_back=ReadBack { .. }";

    fn switch_done(to: &str) -> String {
        format!(
            "2026-10-05T01:17:00.000000Z  INFO kokewm_core::app::tty::hdr: color switch done \
             n=1 to=\"{to}\" shows=\"{to}\" rolled_back=false rollback_failed=false"
        )
    }

    /// s6-hdr: at 144 Hz kokeWM refuses `hdr on` by its rule; at 60 Hz `hdr on --save` makes
    /// one switch and the guard puts SDR back at the exit; the next start shows HDR, and `hdr
    /// off --save` switches back.
    #[test]
    fn the_s6_hdr_runs_follow_kokectls_commands() {
        let refused = "2026-10-05T01:16:30.000001Z exit=1 kokectl output DP-2 hdr on\n  | \
                       kokectl: kokeWM refused: DP-2: HDR up to 60 Hz (hdr_max_refresh_hz in \
                       config.toml's [outputs])\n";
        let report = Report::of(&s6("s6-hdr-144", 143_998, &[], Some(refused))).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(
            text.contains(
                "  ok    kokectl output DP-2 hdr on: exit 1 (expected 1, the answer \
                           naming hdr_max_refresh_hz)\n"
            ),
            "{text}"
        );
        let taken = refused.replace("exit=1", "exit=0");
        let report = Report::of(&s6("s6-hdr-144", 143_998, &[], Some(&taken))).unwrap();
        assert!(!report.passed(), "{report}");

        let on = "2026-10-05T01:16:30.000001Z exit=0 kokectl output DP-2 hdr on --save\n";
        let middle = [switch_done("hdr"), RESTORED.to_owned()];
        let report = Report::of(&s6("s6-hdr-on", 60_000, &middle, Some(on))).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(
            text.contains("  ok    HDR switches: to HDR (expected to HDR)\n"),
            "{text}"
        );

        let off = "2026-10-05T01:16:30.000001Z exit=0 kokectl output DP-2 hdr off --save\n";
        let middle = [HDR_START.to_owned(), switch_done("sdr")];
        let report = Report::of(&s6("s6-hdr-restart", 60_000, &middle, Some(off))).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(
            text.contains("  ok    DP-2 shows HDR from the start\n"),
            "{text}"
        );
        let report = Report::of(&s6(
            "s6-hdr-restart",
            60_000,
            &[switch_done("sdr")],
            Some(off),
        ))
        .unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|f| f.contains("DP-2 shows SDR from the start (expected HDR")),
            "{report}"
        );
    }

    /// kokectl's commands kokeWM could not be reached by, or refused unexpectedly, fail an S6
    /// run; a typing error is the user's, a note.
    #[test]
    fn kokectl_commands_must_reach_kokewm_and_be_taken() {
        let with_log = |log: &str| RunFiles {
            kokectl_log: Some(log.to_owned()),
            ..m2("s6-vt-bind", 143_998, 2)
        };
        let log = "2026-10-05T01:16:00.000001Z exit=0 kokectl output DP-2 scale 1.25\n\
                   2026-10-05T01:16:01.000001Z exit=2 kokectl output DP-2 scal 1.5\n";
        let report = Report::of(&with_log(log)).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(
            text.contains("  ok    kokectl commands: 2, none refused or unanswered\n")
                && text.contains("  note  kokectl commands it did not take (typing errors): 1"),
            "{text}"
        );
        let log = "2026-10-05T01:16:00.000001Z exit=3 kokectl outputs\n\
                   2026-10-05T01:16:01.000001Z exit=1 kokectl output DP-9 scale 1.5\n";
        let report = Report::of(&with_log(log)).unwrap();
        assert_eq!(
            failures(&report),
            ["  FAIL  kokectl commands: 2, 1 refused, 1 unanswered"],
        );
    }

    #[test]
    fn s6_ime_needs_fcitx5_back_after_its_restart() {
        let started = |pid: u32, s: u32| {
            format!(
                "2026-10-05T01:16:{s:02}.000000Z  INFO kokewm_core::app::services: started \
                 client pid={pid} service=InputMethod"
            )
        };
        let restart = [
            "2026-10-05T01:16:10.000000Z  INFO kokewm_core::app::ipc::answer: a restart was \
             asked for over IPC service=InputMethod"
                .to_owned(),
            "2026-10-05T01:16:10.200000Z  INFO kokewm_core::app::services: service exited \
             pid=4100 service=InputMethod status=Signaled(Pid(4100), SIGTERM, false)"
                .to_owned(),
        ];
        let middle = [
            vec![started(4100, 1)],
            restart.to_vec(),
            vec![started(4200, 11)],
        ]
        .concat();
        let report = Report::of(&s6("s6-ime", 143_998, &middle, None)).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(
            text.contains(
                "  ok    the input method: started 2 times, 1 restarts asked over IPC, \
                           back after each\n"
            ),
            "{text}"
        );
        let unrestarted = [started(4100, 1)];
        let report = Report::of(&s6("s6-ime", 143_998, &unrestarted, None)).unwrap();
        assert!(!report.passed(), "no kokectl ime restart: {report}");
        let not_back = [vec![started(4100, 1)], restart.to_vec()].concat();
        let report = Report::of(&s6("s6-ime", 143_998, &not_back, None)).unwrap();
        assert!(!report.passed(), "{report}");
    }

    #[test]
    fn s6_policy_needs_the_host_back_after_it_was_killed() {
        let started = |pid: u32, s: u32| {
            [
                format!(
                    "2026-10-05T01:16:{s:02}.000000Z  INFO kokewm_core::app::services: started \
                     client pid={pid} service=PolicyHost"
                ),
                format!(
                    "2026-10-05T01:16:{s:02}.300000Z  INFO kokewm_core::app::policy::remote: \
                     the policy host said hello host=\"Koke.Policy.Default\""
                ),
            ]
        };
        let killed = [
            "2026-10-05T01:16:20.000000Z  INFO kokewm_core::app::policy::remote: the policy \
             host's process exited connection=1"
                .to_owned(),
            "2026-10-05T01:16:20.010000Z  INFO kokewm_core::app::services: service exited \
             pid=4101 service=PolicyHost status=Signaled(Pid(4101), SIGKILL, false)"
                .to_owned(),
        ];
        let middle = [
            started(4101, 1).to_vec(),
            killed.to_vec(),
            started(4300, 21).to_vec(),
        ]
        .concat();
        let report = Report::of(&s6("s6-policy", 143_998, &middle, None)).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(
            text.contains(
                "  ok    the policy host: started 2 times, 2 hellos, 1 killed, back \
                           after each\n"
            ),
            "{text}"
        );
        let report = Report::of(&s6("s6-policy", 143_998, &started(4101, 1), None)).unwrap();
        assert!(!report.passed(), "never killed: {report}");
        let middle = [started(4101, 1).to_vec(), killed.to_vec()].concat();
        let report = Report::of(&s6("s6-policy", 143_998, &middle, None)).unwrap();
        assert!(!report.passed(), "not back: {report}");
    }
}
