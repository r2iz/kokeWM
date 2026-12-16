// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU device losses of a TTY run (m3-plan 7.1 s7a-lost, 7.2 S7; ADR-021): each loss
//! from kokewm's `gpu lost` line, its rebuild (`gpu recovered n=… outcome=… devices=…`) or
//! kokewm giving up (`gpu lost too often`), and each head's black time; the drivers that
//! injected the losses or ran the GPU hang; and S7's verdict on `RealLoss::Rebuild`.

use std::collections::BTreeSet;
use std::fmt;

use super::clock::{ClockUnknown, RunClock};
use super::drivers::{Driver, DriverEnd};
use super::kokewm_log::LogEvent;
use super::run_dir::RunFiles;
use super::{KOKEWM_CORE, Report, listed};
use crate::stats_log::{Outcome, TtyFrameLine};

/// kokewm's line at each loss it detected.
pub(crate) const GPU_LOST: &str = "gpu lost";
/// kokewm's line at each rebuild, with `n=`, `epoch=`, `timeline_from=`, `outcome=` (a bare
/// word: `outcome=idle`), `devices=`, `cause=` and `submit_failed=` (the report reads `n`,
/// `outcome` and `devices`).
pub(crate) const GPU_RECOVERED: &str = "gpu recovered";
/// kokewm's line when it gave up on the losses.
const GPU_LOST_TOO_OFTEN: &str = "gpu lost too often";

/// Where a run's losses come from, and so the outcome each rebuild must log.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum LossCause {
    /// `kokectl debug gpu-lost` (s7a-lost): `outcome=idle`.
    Injected,
    /// A loss the driver reported and the kernel retired (S7's GPU hang): `outcome=lost-retired`.
    Driver,
}

impl LossCause {
    fn outcome(self) -> &'static str {
        match self {
            Self::Injected => "idle",
            Self::Driver => "lost-retired",
        }
    }

    fn described(self) -> &'static str {
        match self {
            Self::Injected => "an injected loss",
            Self::Driver => "a loss the driver reported",
        }
    }
}

/// A head's black time after a loss.
#[derive(Debug)]
pub(crate) struct Black {
    pub(crate) head: String,
    /// From the loss to the head's first flip of a frame rendered after the rebuild; `None`
    /// if no such frame flipped.
    pub(crate) ms: Option<f64>,
}

/// The fields of a `gpu recovered` line.
#[derive(Debug)]
pub(crate) struct Recovered {
    pub(crate) n: Option<u64>,
    pub(crate) outcome: Option<String>,
    pub(crate) devices: Option<u64>,
}

/// One loss: `gpu lost` lines until its rebuild count as one.
#[derive(Debug)]
pub(crate) struct Loss {
    /// Its number in the run, from 1.
    pub(crate) number: usize,
    /// Each head's black time; empty when it is not known (`unknown`).
    pub(crate) black: Vec<Black>,
    pub(crate) recovered: Option<Recovered>,
    /// Why the black times are not known, if they are not.
    unknown: Option<ClockUnknown>,
}

impl fmt::Display for Loss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "loss {}: ", self.number)?;
        match &self.recovered {
            None => f.write_str("not recovered")?,
            Some(r) => {
                let shown = |v: Option<String>| v.unwrap_or_else(|| "?".to_owned());
                write!(
                    f,
                    "recovered n={} outcome={} devices={}",
                    shown(r.n.map(|n| n.to_string())),
                    shown(r.outcome.clone()),
                    shown(r.devices.map(|d| d.to_string()))
                )?;
            }
        }
        if let Some(unknown) = &self.unknown {
            return write!(f, "; black time not known ({unknown})");
        }
        let heads = self.black.iter().map(|b| match b.ms {
            Some(ms) => format!("{} {ms:.1} ms", b.head),
            None => format!("{} no flip after it", b.head),
        });
        write!(f, "; black {}", listed(heads))
    }
}

impl Loss {
    /// Why this loss was not rebuilt cleanly from a loss of `cause`: not rebuilt, kokewm's
    /// number for it not its place in the run, another outcome, not one device left, its black
    /// times not known, a head that did not flip after it or whose black time is negative.
    /// Empty when it was.
    fn problems(&self, cause: LossCause) -> Vec<String> {
        let n = self.number;
        let Some(recovered) = &self.recovered else {
            return vec![format!("loss {n} was not rebuilt")];
        };
        let mut not = Vec::new();
        if recovered.n != Some(n as u64) {
            let logged = recovered.n.map_or("?".to_owned(), |v| v.to_string());
            not.push(format!("n={logged} for loss {n}"));
        }
        match recovered.outcome.as_deref() {
            Some(outcome) if outcome == cause.outcome() => {}
            Some(other) => not.push(format!(
                "outcome={other} after loss {n}: not {}",
                cause.described()
            )),
            None => not.push(format!("loss {n} has no outcome")),
        }
        if recovered.devices != Some(1) {
            let devices = recovered.devices.map_or("?".to_owned(), |d| d.to_string());
            not.push(format!("devices={devices} after loss {n}"));
        }
        if let Some(unknown) = &self.unknown {
            not.push(format!("black time not known ({unknown})"));
        } else if self.black.is_empty() {
            not.push(format!("no head flipped after loss {n}"));
        }
        for black in &self.black {
            match black.ms {
                None => not.push(format!("{} did not flip after loss {n}", black.head)),
                Some(ms) if ms < 0.0 => not.push(format!(
                    "{}'s black time after loss {n} is negative ({ms:.1} ms)",
                    black.head
                )),
                Some(_) => {}
            }
        }
        not
    }
}

/// The losses of a run, and whether kokewm gave up on them.
#[derive(Debug)]
pub(crate) struct DeviceLosses {
    pub(crate) losses: Vec<Loss>,
    pub(crate) gave_up: bool,
}

impl DeviceLosses {
    /// Why the losses were not each rebuilt cleanly from a loss of `cause`, loss by loss, each
    /// reason once.
    fn problems(&self, cause: LossCause) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for problem in self.losses.iter().flat_map(|l| l.problems(cause)) {
            if !all.contains(&problem) {
                all.push(problem);
            }
        }
        all
    }

    /// The losses kokewm logged among `events`, each head's black time from `stats` placed
    /// by the run's `clock`.
    pub(crate) fn of(
        events: &[LogEvent<'_>],
        stats: &[TtyFrameLine],
        clock: &Result<RunClock, ClockUnknown>,
    ) -> Self {
        let mut found: Vec<(&LogEvent<'_>, Option<&LogEvent<'_>>)> = Vec::new();
        let mut gave_up = false;
        for event in events.iter().filter(|e| e.logged_in(KOKEWM_CORE)) {
            if event.says(GPU_LOST_TOO_OFTEN) {
                gave_up = true;
            } else if event.says(GPU_LOST) {
                if found
                    .last()
                    .is_none_or(|(_, recovered)| recovered.is_some())
                {
                    found.push((event, None));
                }
            } else if event.says(GPU_RECOVERED)
                && let Some((_, recovered @ None)) = found.last_mut()
            {
                *recovered = Some(event);
            }
        }
        let heads: BTreeSet<String> = stats.iter().map(head_of).collect();
        let losses = found
            .iter()
            .enumerate()
            .map(|(i, (lost, recovered))| Loss {
                number: i + 1,
                black: clock
                    .as_ref()
                    .map(|clock| {
                        let span = LossSpan {
                            lost,
                            recovered: *recovered,
                            next_lost: found.get(i + 1).map(|(next, _)| *next),
                        };
                        heads
                            .iter()
                            .map(|head| Black {
                                head: head.clone(),
                                ms: span.black_ms(head, stats, *clock),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                unknown: clock.as_ref().err().cloned(),
                recovered: recovered.map(|e| Recovered {
                    n: e.field("n").and_then(|v| v.parse().ok()),
                    outcome: e.field("outcome").map(str::to_owned),
                    devices: e.field("devices").and_then(|v| v.parse().ok()),
                }),
            })
            .collect();
        Self { losses, gave_up }
    }
}

/// The name of the head of `line`.
fn head_of(line: &TtyFrameLine) -> String {
    line.output.clone().unwrap_or_else(|| "the head".to_owned())
}

/// One loss's stretch of the run: from its `gpu lost` line, through its rebuild, to the next
/// loss's `gpu lost` line, if any.
struct LossSpan<'a, 'l> {
    lost: &'a LogEvent<'l>,
    recovered: Option<&'a LogEvent<'l>>,
    next_lost: Option<&'a LogEvent<'l>>,
}

impl LossSpan<'_, '_> {
    /// `head`'s black time after the loss: to its first flip of a frame rendered after the
    /// rebuild, flipped before the next loss (a flip after it is that loss's, not this one's:
    /// Codex's R-03).
    fn black_ms(&self, head: &str, stats: &[TtyFrameLine], clock: RunClock) -> Option<f64> {
        let lost_at = clock.monotonic_ns(self.lost)?;
        let rebuilt_at = clock.monotonic_ns(self.recovered?)?;
        let next_lost_at = match self.next_lost {
            Some(next) => Some(clock.monotonic_ns(next)?),
            None => None,
        };
        let flip = stats
            .iter()
            .filter(|l| head_of(l) == head && l.frame.outcome == Outcome::Submitted)
            .filter(|l| i128::from(l.frame.t_render) > rebuilt_at)
            .filter_map(|l| l.frame.t_frame_done.map(i128::from))
            .filter(|&flip| next_lost_at.is_none_or(|next| flip < next))
            .min()?;
        Some((flip - lost_at) as f64 / 1e6)
    }
}

/// S7's verdict on `RealLoss::Rebuild` (m3-plan 7.2): accepted only for losses the driver
/// reported and the kernel retired, each rebuilt with one device left and every head
/// flipping after it, in a run that ended with exit code 0 after the GPU hang tool ran to its
/// end with 0.
#[derive(Debug)]
pub(crate) struct S7Acceptance {
    pub(crate) accepted: bool,
    /// The losses when accepted, else why not.
    why: Vec<String>,
}

impl S7Acceptance {
    /// The verdict on the run's `losses`, its exit code `exit` and the GPU hang `tool`'s end.
    pub(crate) fn of(losses: &DeviceLosses, exit: Option<&str>, tool: DriverEnd<'_>) -> Self {
        let mut not = Vec::new();
        // A tool that did not run explains a run without losses (Codex's C4-06).
        if !tool.ok() {
            not.push(tool.to_string());
        }
        if losses.losses.is_empty() {
            not.push("loss: none".to_owned());
        }
        match exit {
            Some("0") => {}
            Some(code) => not.push(format!("exit code {code}")),
            None => not.push("no exit code".to_owned()),
        }
        if losses.gave_up {
            not.push(format!("kokewm gave up ({GPU_LOST_TOO_OFTEN})"));
        }
        not.extend(losses.problems(LossCause::Driver));
        let accepted = not.is_empty();
        let why = if accepted {
            losses.losses.iter().map(Loss::to_string).collect()
        } else {
            not
        };
        Self { accepted, why }
    }
}

impl fmt::Display for S7Acceptance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = if self.accepted {
            "accepted"
        } else {
            "not accepted"
        };
        write!(
            f,
            "S7 acceptance of RealLoss::Rebuild: {verdict} ({})",
            self.why.join("; ")
        )
    }
}

/// The losses a run expects.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExpectedLosses {
    /// None.
    None,
    /// This many injected losses, each rebuilt (s7a-lost).
    Injected(usize),
    /// At least this many losses the user injected, each rebuilt (s8-lost).
    ByHand(usize),
    /// The losses the driver may report after the GPU hang (S7's last run, m3-plan 7.2):
    /// none is a result too, so they are noted with S7's verdict on `RealLoss::Rebuild`.
    Real,
}

impl Report {
    /// The checks of the run's `expected` losses among `events`: for s7a-lost, their count,
    /// each one rebuilt cleanly (`Loss::problems`, with each head's black time from the
    /// stats placed by the run's clock lines) and the loss driver's end, the black times a
    /// note (m3-plan 7.1: about 1 s at most); for s8-lost the same, at least so many, without a
    /// driver (the user injects them, m4-plan 7.1); for the GPU hang, the ends of its driver and
    /// the tool, and S7's verdict on the losses, the run's exit code and the tool's end, a note.
    pub(super) fn check_device_losses(
        &mut self,
        expected: ExpectedLosses,
        events: &[LogEvent<'_>],
        files: &RunFiles,
    ) {
        if expected == ExpectedLosses::None {
            return;
        }
        let stats = files
            .stats
            .as_deref()
            .and_then(|s| crate::stats_log::parse_tty(s).ok())
            .unwrap_or_default();
        let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref());
        let found = DeviceLosses::of(events, &stats, &clock);
        let (count, by_hand) = match expected {
            ExpectedLosses::Injected(count) => (count, false),
            ExpectedLosses::ByHand(at_least) => (at_least, true),
            ExpectedLosses::None | ExpectedLosses::Real => (0, false),
        };
        if expected == ExpectedLosses::Real {
            let tool = DriverEnd::of(Driver::HangTool, files.hang_tool_exit.as_deref());
            for end in [
                DriverEnd::of(Driver::Hang, files.hang_driver_exit.as_deref()),
                tool,
            ] {
                self.require(end.ok(), end.to_string());
            }
            // An accepted verdict names the losses itself; one not accepted names its reasons,
            // and the losses follow.
            let verdict = S7Acceptance::of(&found, files.exit_code.as_deref(), tool);
            let details: Vec<String> = if verdict.accepted {
                Vec::new()
            } else {
                found.losses.iter().map(Loss::to_string).collect()
            };
            self.note_with(verdict.to_string(), details);
            return;
        }
        if !by_hand {
            let driver = DriverEnd::of(Driver::Loss, files.lost_driver_exit.as_deref());
            self.require(driver.ok(), driver.to_string());
        }
        let rebuilt = found
            .losses
            .iter()
            .filter(|l| l.recovered.is_some())
            .count();
        let logged = found.losses.len();
        let mut text = if by_hand {
            format!(
                "GPU device losses: {logged} logged, {rebuilt} rebuilt (at least {count}, \
                 injected by hand)"
            )
        } else {
            format!("GPU device losses: {logged} logged, {rebuilt} rebuilt (expected {count})")
        };
        if found.gave_up {
            text += &format!("; kokewm gave up ({GPU_LOST_TOO_OFTEN})");
        }
        let counted = if by_hand {
            logged >= count
        } else {
            logged == count
        };
        self.require(counted && rebuilt == logged && !found.gave_up, text);
        let problems = found.problems(LossCause::Injected);
        let mut text = "each injected loss rebuilt cleanly (n in order, outcome=idle, devices=1, \
                        every head flipping after it)"
            .to_owned();
        if !problems.is_empty() {
            text += &format!(": {}", problems.join("; "));
        }
        self.require(problems.is_empty(), text);
        self.note_with(
            "black time of each head after each loss (m3-plan 7.1: about 1 s at most)".to_owned(),
            found.losses.iter().map(Loss::to_string),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{DeviceLosses, S7Acceptance};
    use crate::artifacts::Artifacts;
    use crate::stats_log;
    use crate::tty_report::allowlist::screen;
    use crate::tty_report::clock::RunClock;
    use crate::tty_report::drivers::{Driver, DriverEnd};
    use crate::tty_report::run_dir::RunFiles;
    use crate::tty_report::tests::{desk_heads, failures, m2, m2_log, m2_stats};
    use crate::tty_report::{Report, kokewm_log};
    use crate::tty_run_script::{self, sourced};

    /// The run's clock line of `start.txt`: 01:15:00 UTC on 2026-10-09 was 1000 s of
    /// CLOCK_MONOTONIC.
    const CLOCK: &str = "clock: realtime_ns=1791508500000000000 monotonic_ns=1000000000000";
    const NO_CLOCK: &str = "black time not known (no clock line in start.txt)";

    /// The GPU hang tool of a run that ran it to its end.
    fn tool_ran() -> DriverEnd<'static> {
        DriverEnd::of(Driver::HangTool, Some("0"))
    }

    /// A frame of `output` rendered at `render` s of CLOCK_MONOTONIC and flipped at `flip` s.
    fn frame(output: &str, seq: u64, render: f64, flip: f64) -> String {
        let ns = |s: f64| (s * 1e9).round() as u64;
        format!(
            "output={output} seq={seq} t_render={} t_commit={} t_frame_done={} \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq={} in_fence=pending \
             gpu_done=1 wakeups=1\n",
            ns(render),
            ns(render) + 1_000_000,
            ns(flip),
            1000 + seq
        )
    }

    /// kokewm's log: the loss at 01:15:10 (1010 s), `recovered` (a `gpu recovered` line's
    /// fields) at 01:15:10.4 if any, and `end` after.
    fn log(recovered: Option<&str>, end: &[&str]) -> String {
        let mut lines = vec![
            "2026-10-09T01:15:00.000001Z  INFO kokewm: kokewm starting build=x".to_owned(),
            "2026-10-09T01:15:10.000000Z  WARN kokewm_core::app::recovery: gpu lost cause=Injected"
                .to_owned(),
        ];
        if let Some(fields) = recovered {
            lines.push(format!(
                "2026-10-09T01:15:10.400000Z  INFO kokewm_core::app::recovery: gpu recovered {fields}"
            ));
        }
        lines.extend(end.iter().map(|&l| l.to_owned()));
        lines.join("\n") + "\n"
    }

    /// DP-2 flips every 16 ms until the loss, a frame queued before the loss flips after it
    /// (1010.1 s), and its first frame rendered after the recovery flips at 1010.46 s;
    /// HDMI-A-2's at 1010.433 s.
    fn stats() -> String {
        [
            frame("DP-2", 1, 1009.970, 1009.974),
            frame("HDMI-A-2", 1, 1009.975, 1009.990),
            frame("DP-2", 2, 1009.986, 1009.990),
            frame("DP-2", 3, 1009.995, 1010.100),
            frame("HDMI-A-2", 2, 1010.420, 1010.433),
            frame("DP-2", 4, 1010.450, 1010.460),
            frame("DP-2", 5, 1010.466, 1010.476),
        ]
        .concat()
    }

    /// The losses of `log`, placed among `stats` by the clock line `clock` read at the
    /// start and, unchanged, at the end.
    fn losses(log: &str, stats: &str, clock: Option<&str>) -> DeviceLosses {
        let events = kokewm_log::events(log);
        let stats = stats_log::parse_tty(stats).expect("the stats");
        DeviceLosses::of(&events, &stats, &RunClock::of(clock, clock))
    }

    const REBUILT: &str = "n=1 epoch=1 timeline_from=420 outcome=idle devices=1";
    const RETIRED: &str = "n=1 epoch=1 timeline_from=420 outcome=lost-retired devices=1";

    /// m3-plan 7.1: each head's black time after a loss runs from kokewm's `gpu lost` line to
    /// that head's first flip of a frame rendered after the `gpu recovered` line (a frame queued
    /// before the loss that flips after it is no sign of the new device), in CLOCK_MONOTONIC
    /// through the run's clock line; without the clock line, it is not known.
    #[test]
    fn the_report_shows_the_black_time_of_each_head_after_a_loss() {
        let found = losses(&log(Some(REBUILT), &[]), &stats(), Some(CLOCK));

        assert_eq!(found.losses.len(), 1, "{found:?}");
        let loss = &found.losses[0];
        let black: Vec<(&str, Option<String>)> = loss
            .black
            .iter()
            .map(|b| (b.head.as_str(), b.ms.map(|ms| format!("{ms:.1}"))))
            .collect();
        assert_eq!(
            black,
            [
                ("DP-2", Some("460.0".to_owned())),
                ("HDMI-A-2", Some("433.0".to_owned()))
            ]
        );
        let recovered = loss.recovered.as_ref().expect("recovered");
        assert_eq!(recovered.outcome.as_deref(), Some("idle"));
        assert_eq!(recovered.devices, Some(1));
        assert_eq!(
            loss.to_string(),
            "loss 1: recovered n=1 outcome=idle devices=1; black DP-2 460.0 ms, HDMI-A-2 433.0 ms"
        );
        assert!(!found.gave_up);

        let unknown = losses(&log(Some(REBUILT), &[]), &stats(), None);
        assert_eq!(
            unknown.losses[0].to_string(),
            "loss 1: recovered n=1 outcome=idle devices=1; black time not known (no clock line \
             in start.txt)"
        );
        let lost = losses(
            &log(
                None,
                &[
                    "2026-10-09T01:15:10.100000Z ERROR kokewm_core::app::recovery: gpu lost too often",
                ],
            ),
            &stats(),
            Some(CLOCK),
        );
        assert!(lost.gave_up);
        assert_eq!(
            lost.losses[0].to_string(),
            "loss 1: not recovered; black DP-2 no flip after it, HDMI-A-2 no flip after it"
        );
    }

    /// m3-plan 7.2 and plan section 5: S7 accepts `RealLoss::Rebuild` only for a loss the
    /// driver reported and the kernel retired (`outcome=lost-retired`), rebuilt with one device
    /// left, every head flipping after it, and the run ending with 0. No loss (`loss: none`),
    /// an exit 1, a give-up or an injected loss's `outcome=idle` is not accepted.
    #[test]
    fn the_report_states_the_s7_acceptance_result() {
        let accepted = S7Acceptance::of(
            &losses(&log(Some(RETIRED), &[]), &stats(), Some(CLOCK)),
            Some("0"),
            tool_ran(),
        );
        assert!(accepted.accepted, "{accepted}");
        assert_eq!(
            accepted.to_string(),
            "S7 acceptance of RealLoss::Rebuild: accepted (loss 1: recovered n=1 \
             outcome=lost-retired devices=1; black DP-2 460.0 ms, HDMI-A-2 433.0 ms)"
        );

        let none = S7Acceptance::of(
            &losses(
                "2026-10-09T01:15:00.000001Z  INFO kokewm: kokewm starting build=x\n",
                &stats(),
                Some(CLOCK),
            ),
            Some("0"),
            tool_ran(),
        );
        assert!(!none.accepted);
        assert_eq!(
            none.to_string(),
            "S7 acceptance of RealLoss::Rebuild: not accepted (loss: none)"
        );

        for (log, exit, why) in [
            (
                log(Some(REBUILT), &[]),
                "0",
                "outcome=idle after loss 1: not a loss the driver reported",
            ),
            (log(Some(RETIRED), &[]), "1", "exit code 1"),
            (log(None, &[]), "1", "loss 1 was not rebuilt"),
            (
                log(
                    Some("n=1 epoch=1 timeline_from=420 outcome=lost-retired devices=2"),
                    &[],
                ),
                "0",
                "devices=2 after loss 1",
            ),
        ] {
            let verdict =
                S7Acceptance::of(&losses(&log, &stats(), Some(CLOCK)), Some(exit), tool_ran());
            assert!(!verdict.accepted, "{verdict}");
            assert!(verdict.to_string().contains(why), "{why} in {verdict}");
        }
        let no_flip = S7Acceptance::of(
            &losses(
                &log(Some(RETIRED), &[]),
                &frame("DP-2", 1, 1009.970, 1009.974),
                Some(CLOCK),
            ),
            Some("0"),
            tool_ran(),
        );
        assert!(!no_flip.accepted);
        assert!(
            no_flip
                .to_string()
                .contains("DP-2 did not flip after loss 1"),
            "{no_flip}"
        );
    }

    /// The log lines of `rebuilt` losses of an s7a-lost run, each rebuilt, and of `lost` more
    /// that were not.
    fn injected(rebuilt: usize, lost: usize) -> Vec<String> {
        (1..=rebuilt + lost)
            .flat_map(|n| {
                let mut lines = vec![format!(
                    "2026-10-05T01:16:{:02}.000000Z  WARN kokewm_core::app::recovery: gpu lost \
                     cause=Injected",
                    n * 5
                )];
                if n <= rebuilt {
                    lines.push(format!(
                        "2026-10-05T01:16:{:02}.400000Z  INFO kokewm_core::app::recovery: gpu \
                         recovered n={n} epoch={n} timeline_from=420 outcome=idle devices=1",
                        n * 5
                    ));
                }
                lines
            })
            .collect()
    }

    /// An s7a-lost run whose loss driver did its part, with `middle` in kokewm's log.
    fn s7a_lost(middle: &[String]) -> RunFiles {
        RunFiles {
            kokewm_log: Some(m2_log(&desk_heads(143_998), middle)),
            lost_driver_exit: Some("0".to_owned()),
            ..m2("s7a-lost", 143_998, 0)
        }
    }

    /// s7a-lost's clock line: 01:15:00 UTC on 2026-10-05 (the M2 fixtures' day) was 1000 s of
    /// CLOCK_MONOTONIC.
    const S7A_CLOCK: &str = "clock: realtime_ns=1791162900000000000 monotonic_ns=1000000000000";
    /// s7a-lost's end.txt clock line, 300 s later, which agrees with the start's.
    const S7A_END_CLOCK: &str = "clock: realtime_ns=1791163200000000000 monotonic_ns=1300000000000";

    /// The fields of kokewm's `gpu recovered` line after the injected loss `n`.
    fn idle(n: usize) -> String {
        format!("n={n} epoch={n} timeline_from=420 outcome=idle devices=1")
    }

    /// An s7a-lost run with its clock line and five injected losses, loss `n` at 01:16:(5n) and
    /// rebuilt 0.4 s later with the `gpu recovered` fields `recovered(n)`; each head flips a
    /// frame rendered after the rebuild 0.46 s after the loss if `flips(head, n)`.
    fn s7a_lost_rebuilt(
        recovered: impl Fn(usize) -> String,
        flips: impl Fn(&str, usize) -> bool,
    ) -> RunFiles {
        let heads = desk_heads(143_998).map(|(name, ..)| name);
        let mut log = Vec::new();
        let mut stats = m2_stats(&heads, 0);
        for n in 1..=5 {
            log.push(format!(
                "2026-10-05T01:16:{:02}.000000Z  WARN kokewm_core::app::recovery: gpu lost \
                 cause=Injected",
                n * 5
            ));
            log.push(format!(
                "2026-10-05T01:16:{:02}.400000Z  INFO kokewm_core::app::recovery: gpu \
                 recovered {}",
                n * 5,
                recovered(n)
            ));
            let lost_at = 1060.0 + 5.0 * n as f64;
            for head in heads.iter().filter(|h| flips(h, n)) {
                stats += &frame(head, 10 + n as u64, lost_at + 0.45, lost_at + 0.46);
            }
        }
        RunFiles {
            clock: Some(S7A_CLOCK.to_owned()),
            end_clock: Some(S7A_END_CLOCK.to_owned()),
            stats: Some(stats),
            ..s7a_lost(&log)
        }
    }

    const CLEANLY: &str = "each injected loss rebuilt cleanly (n in order, outcome=idle, \
                           devices=1, every head flipping after it)";

    /// m3-plan 7.1: s7a-lost passes with its five injected losses each rebuilt, their WARNs
    /// allowed, and notes each head's black time; fewer rebuilds fail it, and so does a run
    /// without the clock line (s7a-lost writes it, so its black times are always known).
    #[test]
    fn an_s7a_lost_run_needs_its_five_losses_rebuilt() {
        let report = Report::of(&s7a_lost_rebuilt(idle, |_, _| true)).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        for expected in [
            "  ok    GPU device losses: 5 logged, 5 rebuilt (expected 5)\n".to_owned(),
            format!("  ok    {CLEANLY}\n"),
            "  note  black time of each head after each loss (m3-plan 7.1: about 1 s at most)\n"
                .to_owned(),
            "        loss 5: recovered n=5 outcome=idle devices=1; black DP-2 460.0 ms, DP-4 \
             460.0 ms, HDMI-A-2 460.0 ms\n"
                .to_owned(),
        ] {
            assert!(text.contains(&expected), "{expected:?} in\n{text}");
        }

        let report = Report::of(&s7a_lost(&injected(5, 0))).unwrap();
        assert_eq!(
            failures(&report),
            [format!("  FAIL  {CLEANLY}: {NO_CLOCK}")],
            "{report}"
        );

        let report = Report::of(&s7a_lost(&injected(4, 1))).unwrap();
        assert!(
            failures(&report).contains(
                &"  FAIL  GPU device losses: 5 logged, 4 rebuilt (expected 5)".to_owned()
            ),
            "{report}"
        );
        let mut gave_up = injected(2, 1);
        gave_up.push(
            "2026-10-05T01:16:20.000000Z ERROR kokewm_core::app::recovery: gpu lost too often"
                .to_owned(),
        );
        let report = Report::of(&s7a_lost(&gave_up)).unwrap();
        let failed = failures(&report);
        assert!(
            failed.contains(
                &"  FAIL  GPU device losses: 3 logged, 2 rebuilt (expected 5); kokewm gave up (gpu lost \
                  too often)"
                    .to_owned()
            ),
            "{report}"
        );
    }

    /// m3-plan 7.1: s7a-lost needs each of its losses rebuilt cleanly, not only counted: kokewm's
    /// `gpu recovered` lines number them in order, each with an injected loss's `outcome=idle`
    /// and one device left (`gpu.devices` 1), every head flipping a frame rendered after each,
    /// and the black times known and not negative. Each departure fails the run with its reason.
    #[test]
    fn an_s7a_lost_run_needs_each_loss_cleanly_rebuilt() {
        let all = |_: &str, _: usize| true;
        let mut no_clock = s7a_lost_rebuilt(idle, all);
        no_clock.clock = None;
        // A DP-4 frame rendered after loss 5's rebuild (1085.4 s) whose flip is stamped 1 s
        // before the loss (1085 s).
        let mut backwards = s7a_lost_rebuilt(idle, all);
        if let Some(stats) = &mut backwards.stats {
            *stats += &frame("DP-4", 99, 1085.45, 1084.0);
        }
        // CLOCK_REALTIME stepped 35 ms ahead during the run (Codex's C4-08).
        let mut stepped = s7a_lost_rebuilt(idle, all);
        stepped.end_clock =
            Some("clock: realtime_ns=1791163200035000000 monotonic_ns=1300000000000".to_owned());
        let mut no_end = s7a_lost_rebuilt(idle, all);
        no_end.end_clock = None;
        let cases = [
            (
                s7a_lost_rebuilt(
                    |n| match n {
                        3 => idle(n).replace("devices=1", "devices=2"),
                        _ => idle(n),
                    },
                    all,
                ),
                "devices=2 after loss 3",
            ),
            (
                s7a_lost_rebuilt(
                    |n| match n {
                        2 => idle(n).replace("outcome=idle", "outcome=lost-retired"),
                        _ => idle(n),
                    },
                    all,
                ),
                "outcome=lost-retired after loss 2: not an injected loss",
            ),
            (
                s7a_lost_rebuilt(|n| idle(if n == 3 { 2 } else { n }), all),
                "n=2 for loss 3",
            ),
            (
                s7a_lost_rebuilt(idle, |head, n| head != "DP-2" || n < 4),
                "DP-2 did not flip after loss 4",
            ),
            // DP-2 flips nothing between loss 4 and loss 5: its flip after loss 5's rebuild is
            // no sign that loss 4's rebuild drew on it (Codex's R-03).
            (
                s7a_lost_rebuilt(idle, |head, n| head != "DP-2" || n != 4),
                "DP-2 did not flip after loss 4",
            ),
            (no_clock, NO_CLOCK),
            (
                backwards,
                "DP-4's black time after loss 5 is negative (-1000.0 ms)",
            ),
            (
                stepped,
                "black time not known (the clock lines of start.txt and end.txt disagree by \
                 35.0 ms, more than 20 ms: CLOCK_REALTIME stepped during the run)",
            ),
            (no_end, "black time not known (no clock line in end.txt)"),
        ];
        for (files, why) in cases {
            let report = Report::of(&files).unwrap();
            let failed = failures(&report);
            assert!(
                failed
                    .iter()
                    .any(|l| l.starts_with(&format!("  FAIL  {CLEANLY}: ")) && l.contains(why)),
                "{why} in {report}"
            );
            assert!(
                report
                    .to_string()
                    .contains("  ok    GPU device losses: 5 logged, 5 rebuilt (expected 5)\n"),
                "{report}"
            );
        }
    }

    /// kokewm-core's pinned recovery lines, the one copy of them: its test asserts that
    /// kokewm writes them so (ADR-021).
    const PINNED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../kokewm-core/tests/fixtures/recovery-log.txt"
    ));

    /// The readers of kokewm.log read the recovery's lines as kokewm writes them: tty_report
    /// finds the injected loss rebuilt (`outcome=idle`), the retired one rebuilt
    /// (`outcome=lost-retired`), the third not rebuilt and kokewm giving up, and allows the
    /// WARN `gpu lost` lines in s7a-lost only; `tty-run.sh`'s patterns find each rebuild by its
    /// number and the give-up, and its summary screens the lines as tty_report does.
    #[test]
    fn the_readers_read_the_pinned_recovery_lines() {
        let found = losses(PINNED, "", None);
        let read: Vec<String> = found.losses.iter().map(ToString::to_string).collect();
        assert_eq!(
            read,
            [
                "loss 1: recovered n=1 outcome=idle devices=1; black time not known (no clock \
                 line in start.txt)",
                "loss 2: recovered n=2 outcome=lost-retired devices=1; black time not known (no \
                 clock line in start.txt)",
                "loss 3: not recovered; black time not known (no clock line in start.txt)",
            ]
        );
        assert!(found.gave_up);

        let warnings: Vec<&str> = PINNED
            .lines()
            .filter(|l| l.contains(" WARN ") || l.contains(" ERROR "))
            .collect();
        let gave_up = *warnings.last().expect("the give-up");
        assert!(gave_up.contains(" ERROR "), "{gave_up}");
        let artifacts = Artifacts::new("tty_report_pinned_recovery_lines");
        let logged = kokewm_log::events(PINNED);
        for (run, outside) in [("s7a-lost", vec![gave_up]), ("smoke", warnings.clone())] {
            let screened: Vec<&str> = screen(&logged, run)
                .unexpected
                .iter()
                .map(|e| e.line)
                .collect();
            assert_eq!(screened, outside, "tty_report, {run}");
            let summary = tty_run_script::outside_the_allowlist(
                &artifacts,
                &format!("{run}.log"),
                PINNED,
                run,
            );
            assert_eq!(summary, outside, "tty-run.sh, {run}");
        }

        artifacts.write("kokewm.log", PINNED);
        let log = artifacts.path("kokewm.log");
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/tty-run.sh");
        let said = sourced(
            &script,
            r#"echo "rebuilds $(grep -c -E "$GPU_RECOVERED" "$1")"
for n in 1 2 3; do
  if grep -q -E "${GPU_RECOVERED}$n( |\$)" "$1"; then echo "rebuild $n"; fi
done
echo "gave up $(grep -c -E "$GPU_GAVE_UP" "$1")""#,
            &[log.to_str().expect("a UTF-8 path")],
        );
        assert_eq!(said, "rebuilds 2\nrebuild 1\nrebuild 2\ngave up 1\n");
    }

    /// A GPU hang run whose driver and tool ended with 0, with `middle` in kokewm's log.
    fn hang(middle: &[String]) -> RunFiles {
        let run = ["s7", "hang"].join("-");
        RunFiles {
            kokewm_log: Some(m2_log(&desk_heads(143_998), middle)),
            hang_driver_exit: Some("0".to_owned()),
            hang_tool_exit: Some("0".to_owned()),
            ..m2(&run, 143_998, 0)
        }
    }

    /// m3-plan 7.2: the GPU hang run states S7's verdict on `RealLoss::Rebuild` as a note, and
    /// its losses do not fail it: "loss: none" is a result (the kernel reset only the hang's
    /// context), and so is a loss the driver reported, whose WARN the run allows.
    #[test]
    fn the_hang_run_states_the_acceptance_without_failing_on_it() {
        let report = Report::of(&hang(&[])).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        assert!(
            text.contains(
                "  note  S7 acceptance of RealLoss::Rebuild: not accepted (loss: none)\n"
            ),
            "{text}"
        );

        let lost = [
            "2026-10-05T01:16:05.000000Z  WARN kokewm_core::app::recovery: gpu lost cause=Driver"
                .to_owned(),
            "2026-10-05T01:16:05.400000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 \
             epoch=1 timeline_from=420 outcome=lost-retired devices=1"
                .to_owned(),
        ];
        let report = Report::of(&hang(&lost)).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        // The run's files have no clock line, so the black times are not known.
        assert!(
            text.contains(&format!(
                "  note  S7 acceptance of RealLoss::Rebuild: not accepted ({NO_CLOCK})\n"
            )),
            "{text}"
        );
        assert!(
            text.contains("        loss 1: recovered n=1 outcome=lost-retired devices=1"),
            "{text}"
        );

        // The verdict reads the run's exit code.
        let mut ended = hang(&lost);
        ended.exit_code = Some("1".to_owned());
        let text = Report::of(&ended).unwrap().to_string();
        assert!(
            text.contains("S7 acceptance of RealLoss::Rebuild: not accepted (exit code 1; "),
            "{text}"
        );
    }

    /// Codex's C4-06: s7a-lost needs its loss driver to have ended by itself with 0 (each
    /// loss injected and its rebuild seen): a driver that the run's end cut short (no
    /// lost-driver-exit) or that stopped early fails the run, its losses rebuilt or not.
    #[test]
    fn an_s7a_lost_run_needs_its_loss_driver_to_have_done_its_part() {
        let all = |_: &str, _: usize| true;
        let report = Report::of(&s7a_lost_rebuilt(idle, all)).unwrap();
        assert!(
            report
                .to_string()
                .contains("  ok    the loss driver ended with 0 (lost-driver-exit)\n"),
            "{report}"
        );
        for (status, why) in [
            (
                None,
                "  FAIL  the loss driver did not run to its end: no lost-driver-exit",
            ),
            (
                Some("1"),
                "  FAIL  the loss driver ended with 1 (lost-driver-exit)",
            ),
        ] {
            let mut files = s7a_lost_rebuilt(idle, all);
            files.lost_driver_exit = status.map(str::to_owned);
            let report = Report::of(&files).unwrap();
            assert_eq!(failures(&report), [why.to_owned()], "{report}");
        }
    }

    /// Codex's C4-06: the GPU hang run needs its driver and the tool to have ended with 0, and
    /// S7's verdict tells a tool that did not run, or failed, from a hang that lost nothing.
    #[test]
    fn the_hang_run_needs_the_tool_to_have_run() {
        let text = Report::of(&hang(&[])).unwrap().to_string();
        for line in [
            "  ok    the hang driver ended with 0 (hang-driver-exit)\n",
            "  ok    the GPU hang tool ended with 0 (hang-tool-exit)\n",
        ] {
            assert!(text.contains(line), "{line:?} in {text}");
        }

        // A change of the run's files, the failure it makes and S7's verdict then, if one.
        type Case = (fn(&mut RunFiles), &'static str, Option<&'static str>);
        let cases: [Case; 3] = [
            (
                |f| f.hang_tool_exit = None,
                "  FAIL  the GPU hang tool did not run to its end: no hang-tool-exit",
                Some(
                    "  note  S7 acceptance of RealLoss::Rebuild: not accepted (the GPU hang tool \
                     did not run to its end: no hang-tool-exit; loss: none)\n",
                ),
            ),
            (
                |f| f.hang_tool_exit = Some("124".to_owned()),
                "  FAIL  the GPU hang tool ended with 124 (hang-tool-exit)",
                Some(
                    "  note  S7 acceptance of RealLoss::Rebuild: not accepted (the GPU hang tool \
                     ended with 124 (hang-tool-exit); loss: none)\n",
                ),
            ),
            (
                |f| f.hang_driver_exit = None,
                "  FAIL  the hang driver did not run to its end: no hang-driver-exit",
                None,
            ),
        ];
        for (change, failure, verdict) in cases {
            let mut files = hang(&[]);
            change(&mut files);
            let report = Report::of(&files).unwrap();
            assert_eq!(failures(&report), [failure.to_owned()], "{report}");
            if let Some(verdict) = verdict {
                assert!(
                    report.to_string().contains(verdict),
                    "{verdict:?} in {report}"
                );
            }
        }
    }
}
