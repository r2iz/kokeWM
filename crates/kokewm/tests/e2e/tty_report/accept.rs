// SPDX-License-Identifier: GPL-3.0-or-later
//! What the M6 acceptance's runs check beyond a session's, and the two defaults they decide
//! (judgment-log 89, J-5120–J-5123; m6-plan 7's note of 2026-11-06). The first line of each
//! report is what the run ran: S9's line (the build with its commit, kokewm's and kokectl's
//! sha256, the configuration's, the staged host's build, Smithay's rev and kokeWM's patch) with
//! the staged policy host's sha256, the held packages' and the contract's stage Welcome chose.
//! accept-check is judged as S11 judges s11-check (its row and the test client's records).
//! accept-sched carries S9's scheduler A/B (m5a-plan 2.1 の 8), whose verdicts decide the
//! predictive render start's default (12 の 16 (a)) rather than the run. accept-overlay counts
//! the frames whose overlay planes took a client buffer, which decides the overlay default
//! (12 の 8 (a)). A run that cannot decide its default (too few samples or sections, no plane
//! columns, a count cut short or not placed, no overlay candidate offered during the count)
//! fails. [`summary`] brings the three runs of the last build together and ends with
//! `ACCEPT: PASS|FAIL on build <ID>` and the two defaults.

use super::clock::RunClock;
use super::kokectl_log;
use super::kokewm_log::{LogEvent, utc_micros};
use super::run_dir::RunFiles;
use super::s9::{self, HeadPlanes, S9Artifacts, is_hex, plane_frames};
use super::s11::S11Row;
use super::sched_ab::{HeadAb, Section, Setting};
use super::{DESK_144_HZ, KOKEWM_CORE, Report, listed};
use crate::stats_log::{self, TtyFrameLine};

/// The rows of the acceptance a run is, by what the report checks of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum AcceptRow {
    /// accept-check: S11's s11-check (the automatic smoke).
    Check,
    /// accept-sched: S9's scheduler A/B, deciding the predictive render start's default.
    Sched,
    /// accept-overlay: the overlay count, deciding the overlay default.
    Overlay,
}

/// The acceptance's runs in the order `tty-run.sh accept` runs them.
const ROWS: [&str; 3] = ["accept-check", "accept-sched", "accept-overlay"];
/// The A/B's sections each setting needs (s9-sched's: four on and four off; m5a-s9 2.2).
const SECTIONS_EACH: usize = 4;
/// The predictive render start's default: its configuration key and the plan's rule.
const PREDICTIVE: (&str, &str) = ("[scheduler] predictive", "m5a-plan 12 の 16 (a)");
/// The overlay default: its configuration key and the plan's rule.
const OVERLAY: (&str, &str) = ("[scanout] overlay", "m5a-plan 12 の 8 (a)");

/// A default the acceptance decides, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Decision {
    key: &'static str,
    plan: &'static str,
    /// The default the run supports; `None` when it decided nothing.
    on: Option<bool>,
    why: String,
}

impl Decision {
    fn of((key, plan): (&'static str, &'static str), on: Option<bool>, why: String) -> Self {
        Self { key, plan, on, why }
    }

    /// `[scheduler] predictive = true`, or `… = undecided`.
    fn setting(&self) -> String {
        let value = self.on.map_or("undecided".to_owned(), |on| on.to_string());
        format!("{} = {value}", self.key)
    }

    /// The report's line: the rule, the setting it supports and why.
    fn line(&self) -> String {
        format!(
            "the default it supports ({}): {}: {}",
            self.plan,
            self.setting(),
            self.why
        )
    }
}

/// The default the acceptance's run in `files` decides (accept-sched's and accept-overlay's),
/// as its report's line says it; `None` for a run that decides none.
pub(crate) fn decision(files: &RunFiles) -> Option<Decision> {
    match files.run.as_str() {
        "accept-sched" => Some(predictive(&sched_ab(files))),
        "accept-overlay" => Some(overlay(files)),
        _ => None,
    }
}

/// The A/B of each head of the run in `files` over the sections its helper marked (`sched on`,
/// `sched off`, `sched end`), or why there is none: the stats cannot be read, the marks cannot
/// be placed, or a setting has fewer than [`SECTIONS_EACH`] sections.
fn sched_ab(files: &RunFiles) -> Result<Vec<HeadAb>, String> {
    let lines = stats_log::parse_tty(files.stats.as_deref().unwrap_or(""))
        .map_err(|e| format!("stats.log: {e}"))?;
    let sections = ab_sections(files)?;
    let count = |setting: Setting| sections.iter().filter(|s| s.setting == setting).count();
    let (on, off) = (count(Setting::On), count(Setting::Off));
    if on < SECTIONS_EACH || off < SECTIONS_EACH {
        return Err(format!(
            "the A/B's sections (sched on and off, m5a-s9 2.2): on {on}, off {off}; each needs \
             {SECTIONS_EACH}"
        ));
    }
    Ok(DESK_144_HZ
        .iter()
        .map(|head| {
            let of_head: Vec<TtyFrameLine> = lines
                .iter()
                .filter(|l| l.output.as_deref() == Some(head.connector))
                .cloned()
                .collect();
            let refresh_ns = 1_000_000_000 / i64::from(head.refresh_hz);
            HeadAb::of(head.connector, &of_head, &sections, refresh_ns)
        })
        .collect())
}

/// The A/B's sections in the run's `marks.log`, placed in CLOCK_MONOTONIC by the run's clock:
/// each from a `sched on` or `sched off` to the next switch or `sched end`.
fn ab_sections(files: &RunFiles) -> Result<Vec<Section>, String> {
    let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref())
        .map_err(|e| format!("marks.log cannot be placed: {e}"))?;
    let mut bounds: Vec<(i128, Option<Setting>)> = Vec::new();
    for line in files.s9.marks.as_deref().unwrap_or("").lines() {
        let Some((time, mark)) = line.split_once(' ') else {
            continue;
        };
        let setting = match mark {
            "sched on" => Some(Setting::On),
            "sched off" => Some(Setting::Off),
            "sched end" => None,
            _ => continue,
        };
        let micros = utc_micros(time).ok_or_else(|| format!("marks.log: bad time {line}"))?;
        bounds.push((clock.monotonic_ns_of_micros(micros), setting));
    }
    bounds.sort_by_key(|(t, _)| *t);
    Ok(bounds
        .windows(2)
        .filter_map(|w| {
            w[0].1.map(|setting| Section {
                from: w[0].0,
                to: w[1].0,
                setting,
            })
        })
        .collect())
}

/// The predictive render start's default the A/B `ab` supports (12 の 16 (a)): on when every
/// head met each verdict of 2.1 の 8 (the gate's headless A/B passed too: the pre-checks hold
/// the run to it), off when one did not (performance alone: a fault of sync, color or a loss is
/// fixed, not defaulted away); none without an A/B or with a head of too few samples.
fn predictive(ab: &Result<Vec<HeadAb>, String>) -> Decision {
    let heads = match ab {
        Ok(heads) => heads,
        Err(e) => return Decision::of(PREDICTIVE, None, e.clone()),
    };
    let short: Vec<String> = heads.iter().filter_map(HeadAb::too_few_samples).collect();
    if !short.is_empty() {
        return Decision::of(PREDICTIVE, None, short.join("; "));
    }
    let unmet: Vec<String> = heads
        .iter()
        .flat_map(HeadAb::verdicts)
        .filter(|v| !v.passed)
        .map(|v| v.text)
        .collect();
    if unmet.is_empty() {
        Decision::of(
            PREDICTIVE,
            Some(true),
            "every head met 2.1 の 8 (with the gate's headless_scheduler_ab)".to_owned(),
        )
    } else {
        Decision::of(
            PREDICTIVE,
            Some(false),
            format!("2.1 の 8 not met: {}", unmet.join("; ")),
        )
    }
}

/// The overlay default the run in `files` supports (12 の 8 (a)): on when a client buffer was
/// taken on an overlay plane in at least one frame of the run, off when frames of the count
/// (`overlay start` to `overlay end`) offered overlay candidates and none was taken; none when
/// the stats carry no plane columns, the helper's count did not reach its end or cannot be
/// placed, or no frame of the count offered a candidate (the path was not tried there: the
/// warm-up's candidates, from mpv's window as it opened, do not stand for the count). A covered
/// window is still offered (the candidates do not look at what lies over them), so off holds
/// only for an uncovered window, which the user tells.
fn overlay(files: &RunFiles) -> Decision {
    let frames = match plane_frames(files.stats.as_deref().unwrap_or("")) {
        Ok(frames) => frames,
        Err(e) => return Decision::of(OVERLAY, None, format!("the plane columns: {e}")),
    };
    if !frames.iter().any(|f| f.has_columns()) {
        return Decision::of(
            OVERLAY,
            None,
            "no plane columns in the stats: this build writes no overlays=".to_owned(),
        );
    }
    // On and off alike need the count placed (CP-M6-R B2-3): its start and its end, placed by
    // the run's clock, the start before the end.
    let (from, to) = match count_bounds(files) {
        Ok(bounds) => bounds,
        Err(e) => return Decision::of(OVERLAY, None, e),
    };
    let planes: Vec<(&str, HeadPlanes)> = DESK_144_HZ
        .iter()
        .map(|h| {
            let planes = HeadPlanes::of(frames.iter().filter(|f| f.head() == h.connector));
            (h.connector, planes)
        })
        .collect();
    let total: usize = planes.iter().map(|(_, p)| p.overlay_frames).sum();
    let each = listed(
        planes
            .iter()
            .map(|(head, p)| format!("{head} {}", p.overlay_frames)),
    );
    if total > 0 {
        return Decision::of(
            OVERLAY,
            Some(true),
            format!("a client buffer on an overlay plane in {total} frames ({each})"),
        );
    }
    let counted: Vec<_> = frames
        .iter()
        .filter(|f| (from..to).contains(&i128::from(f.t_render())))
        .collect();
    let wanted = HeadPlanes::of(counted.iter().copied()).overlays_wanted;
    if wanted == 0 {
        // Off needs the path tried during the count: a count whose frames offered no
        // candidate (mpv fullscreen, minimized, paused or closed) says nothing of the overlays.
        Decision::of(
            OVERLAY,
            None,
            format!(
                "no overlay candidate during the count ({} frames from overlay start to overlay \
                 end): mpv's window was not a playing window there; run accept-overlay again",
                counted.len()
            ),
        )
    } else {
        Decision::of(
            OVERLAY,
            Some(false),
            format!(
                "never taken in {} frames, {wanted} overlay candidates offered during the count \
                 (off only if nothing covered mpv's window: a covered window is offered too)",
                frames.len()
            ),
        )
    }
}

/// The overlay count's section in CLOCK_MONOTONIC (ns), from the helper's `overlay start` to
/// its `overlay end` in the run's `marks.log`, placed by the run's clock, the start before the
/// end; or why it cannot be (a count without its end did not reach it: cut short).
fn count_bounds(files: &RunFiles) -> Result<(i128, i128), String> {
    let marks = files.s9.marks.as_deref().unwrap_or("");
    let line_of = |words: &str| {
        marks
            .lines()
            .find(|l| l.split_once(' ').is_some_and(|(_, m)| m == words))
    };
    let Some(end) = line_of("overlay end") else {
        return Err("the count did not reach its end (no overlay end in marks.log)".to_owned());
    };
    let start = line_of("overlay start")
        .ok_or("the count cannot be placed: no overlay start in marks.log")?;
    let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref())
        .map_err(|e| format!("the count cannot be placed: {e}"))?;
    let at = |line: &str| -> Result<i128, String> {
        let (time, _) = line.split_once(' ').unwrap_or_default();
        let micros = utc_micros(time).ok_or_else(|| format!("marks.log: bad time {line}"))?;
        Ok(clock.monotonic_ns_of_micros(micros))
    };
    let (from, to) = (at(start)?, at(end)?);
    if from >= to {
        return Err(format!(
            "an invalid overlay count interval (overlay start not before overlay end: {start}; \
             {end})"
        ));
    }
    Ok((from, to))
}

/// A run of the acceptance as [`summary`] reads it: its name, its build, whether its report
/// passed, and the default it decided ([`decision`]).
#[derive(Clone, Debug)]
pub(crate) struct Ran {
    pub(crate) run: String,
    pub(crate) build: Option<String>,
    pub(crate) passed: bool,
    pub(crate) decision: Option<Decision>,
}

/// The acceptance's summary over `runs` in the order they ran (judgment-log 89): each of its
/// rows on the last build (a row that passed on another build does not count), with the default
/// it decided, and the last line `ACCEPT: PASS|FAIL on build <ID>` with the two defaults; a row
/// that did not pass on that build decides nothing. Its text and whether the acceptance passed.
pub(crate) fn summary(runs: &[Ran]) -> (String, bool) {
    let ran: Vec<&Ran> = runs
        .iter()
        .filter(|r| ROWS.contains(&r.run.as_str()))
        .collect();
    let mut predictive = Decision::of(PREDICTIVE, None, String::new());
    let mut overlay = Decision::of(OVERLAY, None, String::new());
    let defaults =
        |p: &Decision, o: &Decision| format!("defaults: {}, {}", p.setting(), o.setting());
    let Some(last) = ran.iter().rev().find_map(|r| r.build.as_deref()) else {
        return (
            format!(
                "ACCEPT: FAIL on build unknown (no run of a known build); {}\n",
                defaults(&predictive, &overlay)
            ),
            false,
        );
    };
    // The last run of a build not known fails the acceptance (CP-M6-R B2-2): which build it
    // was a run of, and so which runs count, cannot be told.
    if ran.last().is_some_and(|r| r.build.is_none()) {
        return (
            format!(
                "ACCEPT: FAIL on build unknown (the last run's build is unknown: {}); {}\n",
                ran.last().map_or("", |r| r.run.as_str()),
                defaults(&predictive, &overlay)
            ),
            false,
        );
    }
    let mut lines = vec![format!(
        "The M6 acceptance's runs on build {last} (judgment-log 89):"
    )];
    let mut missing = Vec::new();
    for row in ROWS {
        // The row's last run of this build or of a build not known (CP-M6-R B2-2: a later run
        // whose build is not known is not passed over for an older pass).
        let on_last = ran
            .iter()
            .rev()
            .find(|r| r.run == row && r.build.as_deref().is_none_or(|b| b == last));
        let row_passed = on_last.is_some_and(|r| r.build.as_deref() == Some(last) && r.passed);
        let elsewhere: Vec<&str> = ran
            .iter()
            .filter(|r| r.run == row && r.build.as_deref() != Some(last) && r.passed)
            .filter_map(|r| r.build.as_deref())
            .collect();
        let verdict = match on_last {
            Some(_) if row_passed => "PASS".to_owned(),
            Some(r) if r.build.is_none() => "FAIL (a run of a build not known)".to_owned(),
            Some(_) => "FAIL".to_owned(),
            None if !elsewhere.is_empty() => format!(
                "not run on this build (passed on {}: does not count)",
                elsewhere.join(", ")
            ),
            None => "not run".to_owned(),
        };
        let decided = on_last
            .filter(|_| row_passed)
            .and_then(|r| r.decision.clone());
        let shown = decided
            .as_ref()
            .map(|d| format!("  {}", d.setting()))
            .unwrap_or_default();
        match (row, decided) {
            ("accept-sched", Some(d)) => predictive = d,
            ("accept-overlay", Some(d)) => overlay = d,
            _ => {}
        }
        if !row_passed {
            missing.push(row);
        }
        lines.push(format!("  {row:<15} {verdict}{shown}"));
    }
    let passed = missing.is_empty();
    lines.push(if passed {
        format!(
            "ACCEPT: PASS on build {last}; {}",
            defaults(&predictive, &overlay)
        )
    } else {
        format!(
            "ACCEPT: FAIL on build {last} (not passed: {}); {}",
            listed(missing.iter().copied()),
            defaults(&predictive, &overlay)
        )
    });
    (lines.join("\n") + "\n", passed)
}

impl Report {
    /// The artifacts of an acceptance run (judgment-log 89), its report's first line: S9's,
    /// with the SDK API, the staged policy host, the held packages and the contract's stage
    /// Welcome chose (kokewm's `a policy host was welcomed` lines). No waybar copy: no
    /// acceptance run starts waybar.
    pub(super) fn check_accept_artifacts(&mut self, files: &RunFiles, events: &[LogEvent<'_>]) {
        let text = "artifacts (judgment-log 89): ";
        let Some(record) = files.run_artifacts.as_deref() else {
            return self.require(false, format!("{text}no artifacts.txt"));
        };
        let parsed = S9Artifacts::parse(record).and_then(|s9| {
            Ok((
                s9,
                s9::field(record, "KokeSdkApi")?,
                s9::field(record, "policy sha256")?,
                s9::field(record, "packages sha256")?,
            ))
        });
        let (s9, sdk, policy, packages) = match parsed {
            Ok(parsed) => parsed,
            Err(e) => return self.require(false, format!("{text}{e}")),
        };
        let (line, mut problems) = s9::artifacts_line(&s9, files);
        for (what, sha) in [
            ("the staged policy host", policy),
            ("the held packages", packages),
        ] {
            if !is_hex(sha, &[64]) {
                problems.push(format!("{what}'s sha256 is not one"));
            }
        }
        let stages: Vec<&str> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("a policy host was welcomed"))
            .filter_map(|e| e.field("version"))
            .collect();
        let mut line = line.replacen("artifacts (m5a-plan 7.0): ", text, 1);
        line += &format!(
            " policy={policy} packages={packages} KokeSdkApi={sdk} welcomed in stage {}",
            if stages.is_empty() {
                "none".to_owned()
            } else {
                stages.join(", ")
            }
        );
        if !problems.is_empty() {
            line += &format!("; {}", problems.join("; "));
        }
        self.require(problems.is_empty(), line);
    }

    /// The checks of the acceptance's row `row` from kokewm's `events` and the run's files.
    pub(super) fn check_accept_row(
        &mut self,
        row: AcceptRow,
        events: &[LogEvent<'_>],
        files: &RunFiles,
    ) {
        match row {
            AcceptRow::Check => {
                self.check_s11_records(files);
                self.check_s11_row(S11Row::Check, events, files);
            }
            AcceptRow::Sched => {
                self.note_planes(files);
                let ab = sched_ab(files);
                for head in ab.iter().flatten() {
                    self.note(head.on.line(&head.head, Setting::On));
                    self.note(head.off.line(&head.head, Setting::Off));
                    if head.too_few_samples().is_none() {
                        for v in head.verdicts() {
                            let met = if v.passed { "met" } else { "not met" };
                            self.note(format!(
                                "the scheduler's A/B (2.1 の 8): {} ({met})",
                                v.text
                            ));
                        }
                    }
                }
                let decided = predictive(&ab);
                self.require(decided.on.is_some(), decided.line());
            }
            AcceptRow::Overlay => {
                self.note_planes(files);
                let commands = kokectl_log::commands(files.kokectl_log.as_deref().unwrap_or(""));
                let asked = commands
                    .iter()
                    .any(|c| c.args == "debug frames" && c.exit == Some(0));
                self.require(
                    asked,
                    format!("kokectl debug frames answered (each frame's planes): {asked}"),
                );
                let decided = overlay(files);
                self.require(decided.on.is_some(), decided.line());
            }
        }
    }

    /// Each head's plane result summary, for the reader (the overlays taken and wanted among
    /// them); nothing when the stats carry no plane columns.
    fn note_planes(&mut self, files: &RunFiles) {
        let Ok(frames) = plane_frames(files.stats.as_deref().unwrap_or("")) else {
            return;
        };
        for head in DESK_144_HZ {
            let planes = HeadPlanes::of(frames.iter().filter(|f| f.head() == head.connector));
            self.note(planes.line(head.connector));
        }
    }
}

#[cfg(test)]
mod tests;
