// SPDX-License-Identifier: GPL-3.0-or-later
//! What S8's runs check beyond a session's (m4-plan 7.0–7.2). The first line of an S8 report
//! is what the run ran (7.0): the build with its commit and kokewm's sha256, the sha256 of the
//! configuration directory as the run read it, the staged policy host's build and the SDK API
//! its skel is written against (`artifacts.txt`, which `tty-run.sh` writes before the run), and
//! the contract's tier the host said hello in. Then each row of 7.1 and 7.2 its own: the heavy
//! effects untried at the start (s8-check), their trials proven (s8-anim, s8-snap-grid), the
//! edges' snapshots released and every head powered off and on (s8-edges), the policy host
//! given up and back (s8-policy), and each head's misses within the gate load's A/B with the
//! GPU time budget untripped (s8-load, s8-real). What the user saw is the user's verdict.

use super::baseline::Baseline;
use super::census;
use super::kokectl_log::{self, KokectlCommand};
use super::kokewm_log::LogEvent;
use super::output_events::OutputEvents;
use super::run_dir::RunFiles;
use super::services::{HELLO, IPC, KEEPS_FAILING, POLICY, POLICY_HOST, RESTART_ASKED, SERVICES};
use super::{Report, listed};

/// The heavy effects' trials (m4-plan 2.1 の 10): an effect on trial, and its proof.
const TRIAL: &str = "kokewm_core::app::trial";
const ON_TRIAL: &str = "a heavy effect is on trial";
const PROVEN: &str = "a heavy effect is proven";
/// The GPU time budget's WARN when it sent effects back to their defaults (ADR-027).
const EFFECTS: &str = "kokewm_core::app::effects";
const OVERRAN: &str = "effects overran twice their GPU time budget";
/// The census kind of the snapshots (a ghost's, a cross-fade's).
const SNAPSHOTS: &str = "gpu.image.snapshot";
/// How many more of kokeWM's GPU misses per 10,000 due flips a head may have than the gate
/// load had without the effects (m4-plan 7.1 s8-load, 2.1 の 9).
const EXTRA_PER_10K: f64 = 1.0;

/// What an S8 run checks beyond the session's checks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct S8Run {
    /// The contract tier each hello of the policy host says, at least one hello; `None` for
    /// a run that may end before the host said hello.
    pub(crate) tier: Option<u32>,
    pub(crate) row: S8Row,
}

/// The row of m4-plan 7.1 or 7.2 a run is, by what the report checks of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum S8Row {
    /// Nothing more than the session's checks and the artifacts.
    Plain,
    /// s8-check: kokectl's `effects status` found the trial markers on and every heavy
    /// effect untried.
    Untried,
    /// s8-anim: a heavy effect went on trial, and each trial was proven.
    Trials,
    /// s8-snap-grid: each trial of the run was proven; a run without one is noted (a row
    /// before it in the session may have proven the grid's cross-fade, which is not tried
    /// again).
    TrialsIfAny,
    /// s8-edges: the last census of the run's kokectl holds no snapshot, and every head was
    /// powered off and on.
    Edges,
    /// s8-policy: kokeWM gave the policy host up, a restart was asked for over IPC after it,
    /// and the host said hello after the restart.
    GiveUp,
    /// s8-load, s8-real: each head's misses of kokeWM's GPU per 10,000 due flips within the
    /// gate load's A/B plus one, and the GPU time budget sent no effect back.
    Load,
}

/// What an S8 run ran, as its `artifacts.txt` records it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RunArtifacts<'a> {
    build: &'a str,
    commit: &'a str,
    kokewm: &'a str,
    config: &'a str,
    host: &'a str,
    sdk: &'a str,
}

impl<'a> RunArtifacts<'a> {
    /// Reads `artifacts.txt`: an error names the first field it lacks.
    fn parse(text: &'a str) -> Result<Self, String> {
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix(": "))
                .map(str::trim)
                .ok_or_else(|| format!("artifacts.txt has no {key}"))
        };
        Ok(Self {
            build: field("build")?,
            commit: field("commit")?,
            kokewm: field("kokewm sha256")?,
            config: field("config sha256")?,
            host: field("host build")?,
            sdk: field("KokeSdkApi")?,
        })
    }
}

/// Whether `text` is lowercase hex digits of one of the lengths `lens` (a hash as git and
/// sha256sum print it).
fn is_hex(text: &str, lens: &[usize]) -> bool {
    lens.contains(&text.len()) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Report {
    /// The artifacts of an S8 run (m4-plan 7.0), its report's first line: `artifacts.txt` of
    /// the run's build, with hashes of their form (CP-M4-R1 S4-4: the commit's, kokewm's and
    /// the configuration's sha256), whose staged host is the same build and whose skel names
    /// its SDK API, and every hello of the policy host in `events` of the contract's `tier`
    /// (at least one), when the run asks for one.
    pub(super) fn check_artifacts(
        &mut self,
        files: &RunFiles,
        events: &[LogEvent<'_>],
        tier: Option<u32>,
    ) {
        let mut tiers: Vec<&str> = Vec::new();
        for event in events {
            if event.logged_in(POLICY) && event.says(HELLO) {
                let version = event.field("version").unwrap_or("?");
                if !tiers.contains(&version) {
                    tiers.push(version);
                }
            }
        }
        let mut said = if tiers.is_empty() {
            "contract tier not said".to_owned()
        } else {
            format!("contract tier {}", tiers.join(", "))
        };
        let tier_ok = tier.is_none_or(|t| tiers == [t.to_string().as_str()]);
        if let Some(t) = tier
            && !tier_ok
        {
            said += &format!(" (expected {t})");
        }
        let text = "artifacts (m4-plan 7.0): ";
        let Some(record) = &files.run_artifacts else {
            return self.require(false, format!("{text}no artifacts.txt; {said}"));
        };
        let record = match RunArtifacts::parse(record) {
            Ok(record) => record,
            Err(e) => return self.require(false, format!("{text}{e}; {said}")),
        };
        let mut problems = Vec::new();
        let run_build = files.build.as_deref().unwrap_or("unknown");
        if record.build != run_build {
            problems.push(format!("the run's build is {run_build}"));
        }
        if record.host != record.build {
            problems.push("the staged host is another build".to_owned());
        }
        if record.sdk.parse::<u32>().is_err() {
            problems.push("the skel names no KokeSdkApi".to_owned());
        }
        if record.kokewm == "none" {
            problems.push("no kokewm to hash".to_owned());
        } else if !is_hex(record.kokewm, &[64]) {
            problems.push("kokewm's sha256 is not one".to_owned());
        }
        if !is_hex(record.commit, &[40, 64]) {
            problems.push("the commit is not a commit's hash".to_owned());
        }
        if !is_hex(record.config, &[64]) {
            problems.push("the configuration's sha256 is not one".to_owned());
        }
        let mut line = format!(
            "{text}build {} (commit {}, kokewm sha256 {}), config sha256 {}, host build {}, \
             KokeSdkApi {}, {said}",
            record.build, record.commit, record.kokewm, record.config, record.host, record.sdk
        );
        if !problems.is_empty() {
            line += &format!("; {}", problems.join("; "));
        }
        self.require(problems.is_empty() && tier_ok, line);
    }

    /// The checks of the S8 row `row` (m4-plan 7.1, 7.2): from kokewm's `events`, its
    /// `outputs` events, the run's files, the frames' `table` and the run's `heads` in order.
    pub(super) fn check_s8_row(
        &mut self,
        row: S8Row,
        events: &[LogEvent<'_>],
        outputs: &OutputEvents,
        files: &RunFiles,
        table: &Baseline,
        heads: &[&str],
    ) {
        let commands = files
            .kokectl_log
            .as_deref()
            .map(kokectl_log::commands)
            .unwrap_or_default();
        match row {
            S8Row::Plain => {}
            S8Row::Untried => self.check_untried(&commands),
            S8Row::Trials => self.check_trials(events, true),
            S8Row::TrialsIfAny => self.check_trials(events, false),
            S8Row::Edges => {
                self.check_snapshots(&commands);
                let cycles: Vec<(&str, usize)> = heads
                    .iter()
                    .map(|&head| {
                        let c = outputs.power_cycles(head);
                        (head, c.count - c.unfinished)
                    })
                    .collect();
                self.require(
                    cycles.iter().all(|&(_, n)| n > 0),
                    format!(
                        "each head powered off and on (m4-plan 7.1 s8-edges): {}",
                        listed(cycles.iter().map(|(head, n)| format!("{head} {n}")))
                    ),
                );
            }
            S8Row::GiveUp => self.check_give_up(events),
            S8Row::Load => {
                self.check_load_ab(files.load_ab.as_deref(), table, heads);
                let overruns: Vec<String> = events
                    .iter()
                    .filter(|e| e.logged_in(EFFECTS) && e.text.starts_with(OVERRAN))
                    .map(|e| e.line.to_owned())
                    .collect();
                let text = if overruns.is_empty() {
                    "the GPU time budget sent no effect back".to_owned()
                } else {
                    format!(
                        "the GPU time budget sent effects back {} times (judge them: m4-plan \
                         7.1 s8-load)",
                        overruns.len()
                    )
                };
                self.require_with(overruns.is_empty(), text, overruns);
            }
        }
    }

    /// s8-check: the last `effects status` of the run's kokectl answered with the markers on
    /// and every heavy effect untried.
    fn check_untried(&mut self, commands: &[KokectlCommand]) {
        let text = "the heavy effects at the start (kokectl effects status)";
        let Some(status) = commands.iter().rfind(|c| c.args == "effects status") else {
            return self.require(false, format!("{text}: not asked"));
        };
        let markers = status
            .answer
            .iter()
            .find_map(|l| l.strip_prefix("trial markers: "))
            .unwrap_or("not said");
        let markers_on = markers.starts_with("on");
        let mut states: Vec<(&str, Vec<&str>)> = Vec::new();
        for line in status
            .answer
            .iter()
            .skip_while(|l| !l.starts_with("effect "))
            .skip(1)
            .take_while(|l| !l.starts_with("budget windows"))
        {
            let mut words = line.split_whitespace();
            let (Some(effect), Some(trial)) = (words.next(), words.next()) else {
                continue;
            };
            match states.iter_mut().find(|(state, _)| *state == trial) {
                Some((_, effects)) => effects.push(effect),
                None => states.push((trial, vec![effect])),
            }
        }
        let all_untried = !states.is_empty() && states.iter().all(|(s, _)| *s == "untried");
        let listing = if states.is_empty() {
            "no effect listed".to_owned()
        } else {
            states
                .iter()
                .map(|(state, effects)| format!("{state}: {}", effects.join(", ")))
                .collect::<Vec<_>>()
                .join("; ")
        };
        self.require(
            status.exit == Some(0) && markers_on && all_untried,
            format!(
                "{text}: markers {}, {listing}",
                if markers_on { "on" } else { markers }
            ),
        );
    }

    /// s8-anim, s8-snap-grid: the effects that went on trial in `events`, each proven; at
    /// least one when `required`.
    fn check_trials(&mut self, events: &[LogEvent<'_>], required: bool) {
        let mut tried: Vec<&str> = Vec::new();
        let mut proven: Vec<&str> = Vec::new();
        for event in events.iter().filter(|e| e.logged_in(TRIAL)) {
            let Some(effect) = event.field("effect") else {
                continue;
            };
            if event.says(ON_TRIAL) && !tried.contains(&effect) {
                tried.push(effect);
            } else if event.says(PROVEN) {
                proven.push(effect);
            }
        }
        let text = "the heavy effects' trials (m4-plan 2.1 の 10)";
        if tried.is_empty() && !required {
            return self.note(format!(
                "{text}: no trial in this run (an effect proven before in the session is not \
                 tried again; kokectl effects status says which)"
            ));
        }
        if tried.is_empty() {
            return self.require(false, format!("{text}: no trial"));
        }
        let states: Vec<String> = tried
            .iter()
            .map(|effect| {
                if proven.contains(effect) {
                    format!("{effect} proven")
                } else {
                    format!("{effect} not proven")
                }
            })
            .collect();
        self.require(
            tried.iter().all(|e| proven.contains(e)),
            format!("{text}: {}", states.join(", ")),
        );
    }

    /// s8-edges: the snapshots of the last `debug census` of the run's kokectl.
    fn check_snapshots(&mut self, commands: &[KokectlCommand]) {
        let text = "snapshots after the edges";
        let Some(last) = commands.iter().rfind(|c| c.args == "debug census") else {
            return self.require(false, format!("{text}: no kokectl debug census"));
        };
        match census::parse(&last.answer.join("\n")) {
            Err(e) => self.require(false, format!("{text}: {e}")),
            Ok(census) => {
                let snapshots = census
                    .kinds
                    .iter()
                    .find(|(name, ..)| name == SNAPSHOTS)
                    .map_or(0, |&(_, count, _)| count);
                self.require(
                    snapshots == 0,
                    format!("{text} (the last kokectl debug census): {SNAPSHOTS} {snapshots}"),
                );
            }
        }
    }

    /// s8-policy: kokeWM gave the policy host up in `events`, a restart was asked for over IPC
    /// after the first give-up, and the host said hello after that restart.
    fn check_give_up(&mut self, events: &[LogEvent<'_>]) {
        let host = |e: &LogEvent<'_>| e.field("service") == Some(POLICY_HOST);
        let gave_up = |e: &&LogEvent<'_>| e.logged_in(SERVICES) && e.says(KEEPS_FAILING) && host(e);
        let times = events.iter().filter(gave_up).count();
        let first = events.iter().position(|e| gave_up(&e));
        let restart = first.and_then(|at| {
            events[at..]
                .iter()
                .position(|e| e.logged_in(IPC) && e.says(RESTART_ASKED) && host(e))
                .map(|p| at + p)
        });
        let hello = restart.and_then(|at| {
            events[at..]
                .iter()
                .position(|e| e.logged_in(POLICY) && e.says(HELLO))
        });
        let mut text = format!("the policy host: kokeWM gave up on it {times} times");
        text += match (first, restart, hello) {
            (None, ..) => " (expected at least once: sh giveup.sh)",
            (Some(_), None, _) => ", then no restart over IPC (kokectl policy restart)",
            (Some(_), Some(_), None) => ", then a restart over IPC but no hello after it",
            (Some(_), Some(_), Some(_)) => ", then a restart over IPC and its hello",
        };
        self.require(hello.is_some(), text);
    }

    /// s8-load, s8-real: each of `heads`' misses of kokeWM's GPU per 10,000 due flips in
    /// `table`, at most the gate load's (`load_ab`, its `load-ab.txt`) without the effects
    /// plus one.
    fn check_load_ab(&mut self, load_ab: Option<&str>, table: &Baseline, heads: &[&str]) {
        let text = "kokeWM's GPU misses per 10k due flips within the load's A/B + 1";
        let Some(load_ab) = load_ab else {
            return self.require(false, format!("{text}: no load-ab.txt"));
        };
        let Some(without) = without_per_10k(load_ab) else {
            return self.require(false, format!("{text}: load-ab.txt has no line without"));
        };
        let rows: Vec<(&str, usize, usize)> = heads
            .iter()
            .map(|&head| {
                let (due, gpu) = table.gpu_misses_of(head);
                (head, due, gpu)
            })
            .collect();
        let over = over_the_bound(&rows, without);
        let rates = listed(
            rows.iter()
                .map(|&(head, due, gpu)| format!("{head} {:.2}", per_10k(due, gpu))),
        );
        self.require_with(
            over.is_empty(),
            format!("{text} ({without} + {EXTRA_PER_10K}): {rates}"),
            over,
        );
    }
}

/// The misses per 10,000 due flips: 0 without due flips.
fn per_10k(due: usize, misses: usize) -> f64 {
    if due == 0 {
        0.0
    } else {
        misses as f64 * 10_000.0 / due as f64
    }
}

/// The misses of kokeWM's GPU per 10,000 due flips without the effects, from the gate
/// load's verdict (`headless_effects_budget_3out`'s `verdict.txt`: `without: p99 … ns, X GPU
/// misses per 10k (N due)`).
pub(crate) fn without_per_10k(text: &str) -> Option<f64> {
    let line = text.lines().find(|l| l.starts_with("without: "))?;
    let (_, after) = line.split_once(", ")?;
    after.split_whitespace().next()?.parse().ok()
}

/// The heads of `heads` (each with its due flips and kokeWM's GPU misses) above `without`
/// plus one per 10,000 due flips, each named with its rate.
pub(crate) fn over_the_bound(heads: &[(&str, usize, usize)], without: f64) -> Vec<String> {
    heads
        .iter()
        .filter(|&&(_, due, gpu)| per_10k(due, gpu) > without + EXTRA_PER_10K)
        .map(|&(head, due, gpu)| {
            format!(
                "{head} {:.2} per 10k ({gpu} of {due} due)",
                per_10k(due, gpu)
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{S8Row, S8Run};
    use crate::tty_report::device_loss::ExpectedLosses;
    use crate::tty_report::flips::Modesets;
    use crate::tty_report::run_dir::RunFiles;
    use crate::tty_report::tests::{BUILD, desk_heads, failures, m2, m2_log};
    use crate::tty_report::{Expectations, Report, RoundTrips, RunEnd, RunKind};

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const SHA: &str = "aa8a1e5b9f0fd4b4e1b1c3c9f0f5d1e6c0d7a9b8e2f3a4b5c6d7e8f9a0b1c2d3";
    const CONFIG_SHA: &str = "c0ffee5b9f0fd4b4e1b1c3c9f0f5d1e6c0d7a9b8e2f3a4b5c6d7e8f9a0b1c2d3";
    /// The A/B of the load the gate ran (scripts/effects-run.sh load): 0.25 of kokeWM's GPU
    /// misses per 10,000 due flips without the effects.
    const LOAD_AB: &str = "\
with the effects: p99 Some(3100000) ns, 0.50 GPU misses per 10k (34560 due)
without: p99 Some(1700000) ns, 0.25 GPU misses per 10k (34560 due)
";

    /// `artifacts.txt` of a run of the build `build` whose staged host is `host`'s.
    fn artifacts(build: &str, host: &str) -> String {
        format!(
            "build: {build}\ncommit: {COMMIT}\nkokewm sha256: {SHA}\nconfig sha256: \
             {CONFIG_SHA}\nhost build: {host}\nKokeSdkApi: 2\n"
        )
    }

    /// The policy host's hello of the contract's version `version` at `time` (mm:ss).
    fn hello(time: &str, version: u32) -> String {
        format!(
            "2026-10-05T01:{time}.000000Z  INFO kokewm_core::app::policy::remote: the policy \
             host said hello host=Koke.Policy.Launcher version={version}"
        )
    }

    /// A clean S8 run `run` (DP-2 at 144 Hz) with `middle` among kokewm's lines, its
    /// artifacts of this build and the load's A/B.
    fn s8(run: &str, middle: &[String]) -> RunFiles {
        RunFiles {
            kokewm_log: Some(m2_log(&desk_heads(143_998), middle)),
            run_artifacts: Some(artifacts(BUILD, BUILD)),
            load_ab: Some(LOAD_AB.to_owned()),
            ..m2(run, 143_998, 0)
        }
    }

    /// The report's lines that hold `words`.
    fn lines_with(report: &Report, words: &str) -> Vec<String> {
        report
            .to_string()
            .lines()
            .filter(|l| l.contains(words))
            .map(str::to_owned)
            .collect()
    }

    /// CP-M4-R1 S4-4: the record's hashes must have their form: a commit's (40 or 64 hex
    /// digits), and sha256s of 64 hex digits (kokewm's may be `none`, a failure of its own).
    /// An empty or cut one fails the first line.
    #[test]
    fn an_s8_record_of_malformed_hashes_fails() {
        let record = |commit: &str, kokewm: &str, config: &str| {
            format!(
                "build: {BUILD}\ncommit: {commit}\nkokewm sha256: {kokewm}\nconfig sha256: \
                 {config}\nhost build: {BUILD}\nKokeSdkApi: 2\n"
            )
        };
        let short = &SHA[..63];
        for (why, artifacts) in [
            ("an empty commit", record("", SHA, CONFIG_SHA)),
            ("a cut commit", record(&COMMIT[..39], SHA, CONFIG_SHA)),
            (
                "a commit of other letters",
                record(&COMMIT.replace('a', "x"), SHA, CONFIG_SHA),
            ),
            ("an empty config sha256", record(COMMIT, SHA, "")),
            ("a cut config sha256", record(COMMIT, SHA, short)),
            ("a cut kokewm sha256", record(COMMIT, short, CONFIG_SHA)),
        ] {
            let report = Report::of(&RunFiles {
                run_artifacts: Some(artifacts),
                ..s8("s8-wobbly", &[hello("15:02", 2)])
            })
            .unwrap();
            let text = report.to_string();
            let first = text.lines().nth(1).unwrap();
            assert!(
                first.starts_with("  FAIL  artifacts (m4-plan 7.0): "),
                "{why}: {text}"
            );
        }
        let sha256_commit = "0123456789abcdef".repeat(4);
        let report = Report::of(&RunFiles {
            run_artifacts: Some(record(&sha256_commit, SHA, CONFIG_SHA)),
            ..s8("s8-wobbly", &[hello("15:02", 2)])
        })
        .unwrap();
        assert!(report.passed(), "a SHA-256 repository's commit: {report}");
    }

    /// The runs of S8-1 and S8-2 as m4-plan 7.1 and 7.2 have them: every run on the three
    /// heads (DP-2 at 144 Hz) with the policy host of the contract's tier 2 (but the check,
    /// which may end before it said hello), each with what its row checks.
    #[test]
    fn the_s8_runs_expect_their_rows() {
        let e = |run: &str| Expectations::of(run).unwrap_or_else(|e| panic!("{e}"));
        let tier2 = |row| Some(S8Run { tier: Some(2), row });
        for (run, s8) in [
            (
                "s8-check",
                Some(S8Run {
                    tier: None,
                    row: S8Row::Untried,
                }),
            ),
            ("s8-anim", tier2(S8Row::Trials)),
            ("s8-wobbly", tier2(S8Row::Plain)),
            ("s8-decor", tier2(S8Row::Plain)),
            ("s8-groups", tier2(S8Row::Plain)),
            ("s8-snap-grid", tier2(S8Row::TrialsIfAny)),
            ("s8-alpha", tier2(S8Row::Plain)),
            ("s8-edges", tier2(S8Row::Edges)),
            ("s8-policy", tier2(S8Row::GiveUp)),
            ("s8-tier2", tier2(S8Row::Plain)),
            ("s8-load", tier2(S8Row::Load)),
            ("s8-lost", tier2(S8Row::Plain)),
            ("s8-real", tier2(S8Row::Load)),
            ("s8-restart", tier2(S8Row::Plain)),
        ] {
            let expected = e(run);
            assert_eq!(expected.s8, s8, "{run}");
            assert_eq!(expected.kind, RunKind::Frames, "{run}");
            assert_eq!(
                expected.heads.map(|h| h.len()),
                Some(3),
                "{run} drives the three heads"
            );
            let end = if run == "s8-check" {
                RunEnd::Exits
            } else {
                RunEnd::Binding
            };
            assert_eq!(expected.end, end, "{run}");
            let losses = if run == "s8-lost" {
                ExpectedLosses::ByHand(4)
            } else {
                ExpectedLosses::None
            };
            assert_eq!(expected.losses, losses, "{run}");
            assert_eq!(
                expected.own_session,
                matches!(run, "s8-real" | "s8-restart"),
                "{run}"
            );
        }
        assert_eq!(e("s8-edges").round_trips, RoundTrips::AtLeast(1));
        assert_eq!(e("s8-edges").modesets, Modesets::AtEvents);
        assert_eq!(e("s7a-ime").s8, None);
    }

    /// The artifacts (m4-plan 7.0) are an S8 report's first line: the build with its commit
    /// and kokewm's sha256, the configuration's sha256, the staged host's build and its SDK
    /// API, the contract's tier the host said hello in. It fails without the record, for a
    /// record or a host of another build, and for a host of another tier or none.
    #[test]
    fn the_artifacts_are_the_first_line_of_an_s8_report() {
        let clean = Report::of(&s8("s8-wobbly", &[hello("15:02", 2)])).unwrap();
        assert!(clean.passed(), "{clean}");
        let text = clean.to_string();
        let first = text.lines().nth(1).unwrap();
        assert_eq!(
            first,
            format!(
                "  ok    artifacts (m4-plan 7.0): build {BUILD} (commit {COMMIT}, kokewm sha256 \
                 {SHA}), config sha256 {CONFIG_SHA}, host build {BUILD}, KokeSdkApi 2, \
                 contract tier 2"
            ),
            "{text}"
        );

        let failed_first = |files: RunFiles, why: &str| {
            let report = Report::of(&files).unwrap();
            let text = report.to_string();
            let first = text.lines().nth(1).unwrap();
            assert!(
                first.starts_with("  FAIL  artifacts (m4-plan 7.0): "),
                "{why}: {text}"
            );
            first.to_owned()
        };
        let none = failed_first(
            RunFiles {
                run_artifacts: None,
                ..s8("s8-wobbly", &[hello("15:02", 2)])
            },
            "no record",
        );
        assert!(none.contains("no artifacts.txt"), "{none}");
        let other = failed_first(
            RunFiles {
                run_artifacts: Some(artifacts("another-build", "another-build")),
                ..s8("s8-wobbly", &[hello("15:02", 2)])
            },
            "a record of another build",
        );
        assert!(other.contains("the run's build is"), "{other}");
        failed_first(
            RunFiles {
                run_artifacts: Some(artifacts(BUILD, "another-build")),
                ..s8("s8-wobbly", &[hello("15:02", 2)])
            },
            "a host of another build",
        );
        let tier1 = failed_first(
            s8("s8-wobbly", &[hello("15:02", 2), hello("16:02", 1)]),
            "a host of tier 1",
        );
        assert!(tier1.contains("contract tier 2, 1 (expected 2)"), "{tier1}");
        let silent = failed_first(s8("s8-wobbly", &[]), "no hello");
        assert!(
            silent.contains("contract tier not said (expected 2)"),
            "{silent}"
        );
        // The check may end before the host said hello.
        let check = Report::of(&s8("s8-check", &[])).unwrap();
        let first = check.to_string().lines().nth(1).unwrap().to_owned();
        assert!(
            first.starts_with("  ok    artifacts (m4-plan 7.0): ")
                && first.ends_with("contract tier not said"),
            "{check}"
        );
        // A run of another session has no such line.
        let s7a = Report::of(&m2("s7a-ime", 143_998, 0)).unwrap();
        assert!(lines_with(&s7a, "artifacts").is_empty(), "{s7a}");
    }

    /// s8-check (m4-plan 7.1): kokectl's `effects status` from its client found the trial
    /// markers on and every heavy effect untried, a fresh state directory.
    #[test]
    fn s8_check_needs_every_heavy_effect_untried() {
        let status = |rows: &str| {
            format!(
                "2026-10-05T01:15:05.000001Z exit=0 kokectl effects status\n  | trial markers: \
                 on (build {BUILD})\n  | effect        trial        budget\n{rows}"
            )
        };
        let untried = "  | zap           untried      -\n  | crossfade     untried      -\n";
        let report = Report::of(&RunFiles {
            kokectl_log: Some(status(untried)),
            ..s8("s8-check", &[])
        })
        .unwrap();
        assert_eq!(
            lines_with(&report, "heavy effects"),
            [
                "  ok    the heavy effects at the start (kokectl effects status): markers on, \
              untried: zap, crossfade"
            ]
        );
        for (log, why) in [
            (
                status("  | zap           proven       -\n  | crossfade     untried      -\n"),
                "proven: zap",
            ),
            (String::new(), "not asked"),
        ] {
            let report = Report::of(&RunFiles {
                kokectl_log: Some(log),
                ..s8("s8-check", &[])
            })
            .unwrap();
            let line = lines_with(&report, "heavy effects");
            assert!(
                line.len() == 1 && line[0].starts_with("  FAIL") && line[0].contains(why),
                "{why}: {report}"
            );
        }
    }

    /// s8-anim and s8-snap-grid (m4-plan 7.1): a heavy effect went on trial, and each trial
    /// was proven (its marker written, then removed after 10 s without a loss).
    #[test]
    fn a_trial_run_needs_each_trial_proven() {
        let trial = |time: &str, effect: &str| {
            format!(
                "2026-10-05T01:{time}.000000Z  INFO kokewm_core::app::trial: a heavy effect is \
                 on trial effect={effect} generation=1"
            )
        };
        let proven = |time: &str, effect: &str| {
            format!(
                "2026-10-05T01:{time}.000000Z  INFO kokewm_core::app::trial: a heavy effect is \
                 proven effect={effect}"
            )
        };
        let report = |middle: &[String]| {
            let mut lines = vec![hello("15:02", 2)];
            lines.extend_from_slice(middle);
            Report::of(&s8("s8-anim", &lines)).unwrap()
        };
        let ok = report(&[trial("16:00", "zap"), proven("16:11", "zap")]);
        assert_eq!(
            lines_with(&ok, "trials"),
            ["  ok    the heavy effects' trials (m4-plan 2.1 の 10): zap proven"]
        );
        let open = report(&[
            trial("16:00", "zap"),
            trial("16:30", "crossfade"),
            proven("16:11", "zap"),
        ]);
        let line = lines_with(&open, "trials");
        assert!(
            line[0].starts_with("  FAIL") && line[0].contains("crossfade not proven"),
            "{open}"
        );
        let none = report(&[]);
        let line = lines_with(&none, "trials");
        assert!(
            line[0].starts_with("  FAIL") && line[0].contains("no trial"),
            "{none}"
        );
    }

    /// s8-snap-grid (m4-plan 7.1) comes after rows that may already have proven the grid's
    /// cross-fade in the same session (a proven effect is not tried again): a run without a
    /// trial is noted, while a trial it started must still be proven.
    #[test]
    fn s8_snap_grid_needs_its_trials_proven_but_no_new_one() {
        let report = |middle: &[String]| {
            let mut lines = vec![hello("15:02", 2)];
            lines.extend_from_slice(middle);
            Report::of(&s8("s8-snap-grid", &lines)).unwrap()
        };
        let none = report(&[]);
        let line = lines_with(&none, "trials");
        assert!(
            line[0].starts_with("  note") && line[0].contains("no trial in this run"),
            "{none}"
        );
        assert!(none.passed(), "{none}");
        let open = report(&[
            "2026-10-05T01:16:00.000000Z  INFO kokewm_core::app::trial: a heavy effect is on \
             trial effect=crossfade generation=1"
                .to_owned(),
        ]);
        let line = lines_with(&open, "trials");
        assert!(
            line[0].starts_with("  FAIL") && line[0].contains("crossfade not proven"),
            "{open}"
        );
    }

    /// S8-2 (m4-plan 7.2) is the login's own session: the portals and gvfs its apps start,
    /// and the portals the script stops after it, are its own, so their change is noted;
    /// S8-1's runs keep them as they were.
    #[test]
    fn s8_2_notes_the_change_of_its_own_sessions_portals() {
        let changed = |run: &str| {
            let mut files = s8(run, &[hello("15:02", 2)]);
            files.session = [
                Some(
                    "portal and gvfs processes:\n      1 /usr/lib/xdg-desktop-portal\n".to_owned(),
                ),
                Some("portal and gvfs processes:\n      2 /usr/lib/gvfsd\n".to_owned()),
            ];
            Report::of(&files).unwrap()
        };
        for run in ["s8-real", "s8-restart"] {
            let report = changed(run);
            let line = lines_with(&report, "portal and gvfs");
            assert!(line[0].starts_with("  note"), "{run}: {report}");
        }
        let report = changed("s8-load");
        let line = lines_with(&report, "portal and gvfs");
        assert!(line[0].starts_with("  FAIL"), "{report}");
    }

    /// s8-edges (m4-plan 7.1): every head was powered off and on, and the last census of
    /// the run's kokectl holds no snapshot (a ghost's was released).
    #[test]
    fn s8_edges_needs_the_snapshots_released_and_every_head_powered_off_and_on() {
        let power = |time: &str, what: &str| {
            ["HDMI-A-2", "DP-2", "DP-4"].map(|head| {
                format!(
                    "2026-10-05T01:{time}.000000Z  INFO kokewm_core::app::tty::power: the head \
                     is powered {what} connector={head}"
                )
            })
        };
        let mut middle = vec![hello("15:02", 2)];
        middle.extend(power("16:00", "off"));
        middle.extend(power("16:05", "on"));
        let census = |snapshots: u32| {
            format!(
                "2026-10-05T01:16:10.000001Z exit=0 kokectl debug census\n  | clients          \
                 5 0\n  | gpu.image.snapshot {snapshots} {}\n",
                u64::from(snapshots) * 33_177_600
            )
        };
        let report = |kokectl: Option<String>, middle: &[String]| {
            Report::of(&RunFiles {
                kokectl_log: kokectl,
                ..s8("s8-edges", middle)
            })
            .unwrap()
        };
        let ok = report(Some(census(0)), &middle);
        assert_eq!(
            lines_with(&ok, "snapshots"),
            [
                "  ok    snapshots after the edges (the last kokectl debug census): \
              gpu.image.snapshot 0"
            ]
        );
        assert_eq!(
            lines_with(&ok, "powered off and on"),
            [
                "  ok    each head powered off and on (m4-plan 7.1 s8-edges): HDMI-A-2 1, DP-2 1, \
              DP-4 1"
            ]
        );
        let kept = report(Some(census(2)), &middle);
        assert!(
            lines_with(&kept, "snapshots")[0].starts_with("  FAIL"),
            "{kept}"
        );
        let unasked = report(None, &middle);
        assert!(
            lines_with(&unasked, "snapshots")[0].contains("no kokectl debug census"),
            "{unasked}"
        );
        let unpowered = report(Some(census(0)), &[hello("15:02", 2)]);
        assert!(
            lines_with(&unpowered, "powered off and on")[0].starts_with("  FAIL"),
            "{unpowered}"
        );
    }

    /// s8-policy (m4-plan 7.1): kokeWM gave up on the host (five failures in 20 s), a restart
    /// was asked for over IPC after it, and the host said hello again after the restart; the
    /// give-up's WARN is allowed in s8-policy alone.
    #[test]
    fn s8_policy_needs_the_give_up_then_a_restart_and_a_hello() {
        const GAVE_UP: &str = "2026-10-05T01:16:20.000000Z  WARN kokewm_core::app::services: a \
                               service keeps failing; it is not started again until a restart \
                               is asked for service=PolicyHost";
        const RESTART: &str = "2026-10-05T01:17:00.000000Z  INFO kokewm_core::app::ipc: a \
                               restart was asked for over IPC service=PolicyHost";
        let report = |run: &str, middle: &[&str], after: Option<String>| {
            let mut lines = vec![hello("15:02", 2)];
            lines.extend(middle.iter().map(|&l| l.to_owned()));
            lines.extend(after);
            Report::of(&s8(run, &lines)).unwrap()
        };
        let ok = report("s8-policy", &[GAVE_UP, RESTART], Some(hello("17:03", 2)));
        assert!(ok.passed(), "{ok}");
        assert_eq!(
            lines_with(&ok, "gave up"),
            [
                "  ok    the policy host: kokeWM gave up on it 1 times, then a restart over IPC \
              and its hello"
            ]
        );
        for (middle, after, why) in [
            (&[RESTART][..], Some(hello("17:03", 2)), "no give-up"),
            (&[GAVE_UP][..], Some(hello("17:03", 2)), "no restart"),
            (&[GAVE_UP, RESTART][..], None, "no hello after the restart"),
        ] {
            let failed = report("s8-policy", middle, after);
            let line = lines_with(&failed, "gave up");
            assert!(line[0].starts_with("  FAIL"), "{why}: {failed}");
        }
        let elsewhere = report("s8-groups", &[GAVE_UP, RESTART], Some(hello("17:03", 2)));
        assert!(
            failures(&elsewhere)
                .iter()
                .any(|l| l.contains("WARN and ERROR outside the allowlist: 1")),
            "{elsewhere}"
        );
    }

    /// s8-load and s8-real (m4-plan 7.1, 7.2): each head's misses of kokeWM's GPU per
    /// 10,000 due flips are at most the A/B of the gate's load without the effects plus one,
    /// and the GPU time budget sent no effect back.
    #[test]
    fn the_load_holds_each_heads_gpu_misses_within_the_ab() {
        assert_eq!(super::without_per_10k(LOAD_AB), Some(0.25));
        assert_eq!(super::without_per_10k("with the effects: x\n"), None);
        assert_eq!(
            super::over_the_bound(&[("DP-2", 20_000, 2), ("DP-4", 10_000, 2)], 0.25),
            ["DP-4 2.00 per 10k (2 of 10000 due)"]
        );
        assert!(super::over_the_bound(&[("DP-2", 0, 0)], 0.25).is_empty());

        let ok = Report::of(&s8("s8-load", &[hello("15:02", 2)])).unwrap();
        assert_eq!(
            lines_with(&ok, "the load's A/B"),
            [
                "  ok    kokeWM's GPU misses per 10k due flips within the load's A/B + 1 \
              (0.25 + 1): HDMI-A-2 0.00, DP-2 0.00, DP-4 0.00"
            ]
        );
        assert_eq!(
            lines_with(&ok, "the GPU time budget sent"),
            ["  ok    the GPU time budget sent no effect back"]
        );
        let unbound = Report::of(&RunFiles {
            load_ab: None,
            ..s8("s8-real", &[hello("15:02", 2)])
        })
        .unwrap();
        assert!(
            lines_with(&unbound, "the load's A/B")[0].contains("no load-ab.txt"),
            "{unbound}"
        );
        let tripped = Report::of(&s8(
            "s8-load",
            &[
                hello("15:02", 2),
                "2026-10-05T01:16:00.000000Z  WARN kokewm_core::app::effects: effects overran \
                 twice their GPU time budget in at least half of the latest submissions: they \
                 fall back to their defaults for the session (kokectl effects reset, or a reload \
                 of the configuration, brings them back) effects=[\"expo\"] pass=\"layer\""
                    .to_owned(),
            ],
        ))
        .unwrap();
        assert!(
            lines_with(&tripped, "the GPU time budget sent")[0].starts_with("  FAIL"),
            "{tripped}"
        );
    }

    /// s8-lost (m4-plan 7.1): the user injects at least four losses, each rebuilt.
    #[test]
    fn s8_lost_needs_four_losses_by_hand() {
        let report = Report::of(&s8("s8-lost", &[hello("15:02", 2)])).unwrap();
        assert_eq!(
            lines_with(&report, "GPU device losses"),
            ["  FAIL  GPU device losses: 0 logged, 0 rebuilt (at least 4, injected by hand)"]
        );
    }
}
