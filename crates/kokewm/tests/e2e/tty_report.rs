// SPDX-License-Identifier: GPL-3.0-or-later
//! The report of one `scripts/tty-run.sh` run directory (plan 5.5, 8.3): what kokewm logged
//! and flipped, checked against what that run expects (plan 7.4; M1b plan 7 for S4; M2 plan
//! 7.2–7.6 for S5a to S6b; m3-plan 7.1 and 7.2 for S7a and S7), with a verdict. The agent
//! runs it on the directories of the user's sessions (S3a, S3, S4, S5a, S5, S6a, S6b, S7a,
//! S7, S8, S9, S10, S11, and the M6 acceptance that replaced S9–S11: judgment-log 89), which it
//! writes `report.txt` into (a relative directory is taken from the workspace root):
//!
//! ```text
//! KOKEWM_TTY_RUN=target/tty-runs/<dir>[:<dir>...] cargo test --offline -p kokewm \
//!   --features e2e --test e2e -- --ignored --exact tty_report::tests::tty_run_report --nocapture
//! ```
//!
//! What it leaves to be read by hand: what the user saw, the HDR probe's table, the
//! distribution of the commit-to-flip times, the time from each activation to its first
//! flip in M1's runs (M2's are a note), and the kernel log beyond the display errors.

mod accept;
mod allowlist;
mod baseline;
mod census;
mod clock;
mod color;
mod device_loss;
mod drivers;
mod drm_debug;
mod exercise;
pub(crate) mod flips;
mod heads;
mod kokectl_log;
mod kokewm_log;
mod latency;
pub(crate) mod misses;
mod names;
mod output_events;
mod run_dir;
mod s10;
mod s11;
mod s8;
mod s9;
pub(crate) mod sched_ab;
mod services;
mod session;

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use accept::AcceptRow;
use baseline::{Baseline, HeadFlips};
use color::{ColorEvents, Restore, Shown, Switch};
use device_loss::ExpectedLosses;
use exercise::{Exercise, HdrSteps};
use flips::Modesets;
use heads::HeadEvents;
use kokewm_log::{Level, LogEvent};
use output_events::OutputEvents;
use run_dir::RunFiles;
use s8::{S8Row, S8Run};
use s9::S9Row;
use s10::S10Row;
use s11::S11Row;
use session::SessionEvents;

use crate::stats_log::{self, TtyFrameLine};

/// The report of one run: the checks of what the run expects, and notes.
#[derive(Debug)]
pub(crate) struct Report {
    /// The run directory's name.
    name: String,
    checks: Vec<Check>,
}

/// One line of a report.
#[derive(Debug)]
struct Check {
    verdict: Verdict,
    text: String,
    /// The lines that show why, such as the unexpected log lines.
    details: Vec<String>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Verdict {
    Passed,
    Failed,
    /// For the reader; no condition of the run.
    Note,
}

/// kokewm-core, which logs the session's lines.
const KOKEWM_CORE: &str = "kokewm_core";
/// The bin, which logs the build.
const KOKEWM_BIN: &str = "kokewm";
/// The module of the exit summary.
const STOP: &str = "kokewm_core::app::stop";
/// The module of the presenter's errors.
const DRM_OUTPUT: &str = "kokewm_core::output::drm";
/// The module of what a binding asks of the loop, which logs the exit binding.
const ACTIONS: &str = "kokewm_core::app::actions";
const EXIT_BINDING: &str = "exiting on a binding";
const NEEDS_SYNC: &str = "needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD";
/// The details, or the frames, a check names at most.
const MAX_DETAILS: usize = 10;
/// The run's last stretch whose frames carry the shm load (s7a-baseline's flood, which
/// `tty-run.sh` starts 70 s before the run's end).
const SHM_LOAD_SPAN: Duration = Duration::from_secs(60);

impl Report {
    /// Reads and checks the run directory `dir`.
    pub(crate) fn of_dir(dir: &Path) -> Result<Self, String> {
        Self::of(&RunFiles::read(dir)?)
    }

    /// Checks the files of a run; an error for a run `tty-run.sh` does not have.
    fn of(files: &RunFiles) -> Result<Self, String> {
        let expect = Expectations::of(&files.run)?;
        let mut report = Self {
            name: files.name.clone(),
            checks: Vec::new(),
        };
        // What an S8 run ran is its report's first line (m4-plan 7.0).
        if let Some(s8) = expect.s8 {
            let events = files
                .kokewm_log
                .as_deref()
                .map(kokewm_log::events)
                .unwrap_or_default();
            report.check_artifacts(files, &events, s8.tier);
        }
        // So is an S9 run's (m5a-plan 7.0), and an S10 run's (m5b-plan 7.0).
        if expect.s9.is_some() {
            report.check_s9_artifacts(files);
        }
        if expect.s10.is_some() {
            report.check_s10_artifacts(files);
        }
        // And an S11 run's (m6-plan 7.0), with the stage Welcome chose; then its test
        // client's records (m6-s11 3).
        if expect.s11.is_some() {
            let events = files
                .kokewm_log
                .as_deref()
                .map(kokewm_log::events)
                .unwrap_or_default();
            report.check_s11_artifacts(files, &events);
            report.check_s11_records(files);
        }
        // And an acceptance run's (judgment-log 89): S9's line with the policy host and the
        // held packages.
        if expect.accept.is_some() {
            let events = files
                .kokewm_log
                .as_deref()
                .map(kokewm_log::events)
                .unwrap_or_default();
            report.check_accept_artifacts(files, &events);
        }
        if let Some(why) = &files.not_started {
            report.require(false, format!("started: {}", why.trim()));
            return Ok(report);
        }
        let code = expect.end.exit_code();
        report.require(
            files.exit_code.as_deref() == Some(code),
            match (&files.exit_code, expect.end) {
                (None, _) => "exit code: no exit-code file".to_owned(),
                (Some(logged), RunEnd::Exits | RunEnd::Binding) => format!("exit code {logged}"),
                (Some(logged), RunEnd::Killed) => {
                    format!("exit code {logged} (expected {code}: KILLed on purpose)")
                }
            },
        );
        match (expect.kind, &files.kokewm_log) {
            (RunKind::DrmInfo, _) => report.check_drm_info(files),
            (RunKind::K0, _) => report.check_k0(files),
            (RunKind::Probe, _) => report.note(
                "the HDR probe: its table (hdr-probe.log) and what the user saw are read by hand"
                    .to_owned(),
            ),
            (_, None) => report.require(false, "kokewm.log: none".to_owned()),
            (_, Some(log)) => {
                let events = kokewm_log::events(log);
                report.check_exit(&events, files, &expect);
                report.check_log(log, &events, &files.run);
                let heads = heads::head_events(&events);
                report.check_format(&events, &heads, &expect);
                if let Some(expected) = expect.heads {
                    report.check_heads(&heads, expected, expect.kind);
                }
                if let Some(expected) = &expect.color {
                    report.check_color(&events, &color::color_events(&events), expected);
                }
                if expect.kind == RunKind::Frames {
                    let session = session::session_events(&events);
                    let outputs = output_events::output_events(&events);
                    let table =
                        report.check_frames(files.stats.as_deref(), &session, &outputs, &expect);
                    report.check_session(&session, &expect);
                    let names: Vec<&str> = expect
                        .heads
                        .unwrap_or(&[])
                        .iter()
                        .map(|h| h.connector)
                        .collect();
                    let services = services::service_events(&events);
                    report.check_exercise(expect.exercise, &names, &outputs, &services, files);
                    if let Some(steps) = &expect.hdr {
                        report.check_hdr_steps(steps, &events);
                    }
                    report.check_kokectl(files, expect.hdr.as_ref());
                    report.check_device_losses(expect.losses, &events, files);
                    if let Some(s8) = expect.s8 {
                        report.check_s8_row(s8.row, &events, &outputs, files, &table, &names);
                    }
                    if let Some(row) = expect.s9 {
                        report.check_s9_row(row, &events, files, &names);
                    }
                    if let Some(row) = expect.s10 {
                        report.check_s10_row(row, &events, files, &names);
                    }
                    if let Some(row) = expect.s11 {
                        report.check_s11_row(row, &events, files);
                    }
                    if let Some(row) = expect.accept {
                        report.check_accept_row(row, &events, files);
                    }
                }
            }
        }
        report.check_host(files, expect.own_session);
        Ok(report)
    }

    /// Whether every check passed.
    pub(crate) fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.verdict != Verdict::Failed)
    }

    /// How kokewm ended (plan 8.3, the exit): the build it was, and its exit summary.
    fn check_exit(&mut self, events: &[LogEvent<'_>], files: &RunFiles, expect: &Expectations) {
        let logged = events
            .iter()
            .find(|e| e.logged_in(KOKEWM_BIN) && e.says("kokewm starting"))
            .and_then(|e| e.field("build"));
        let expected = files.build.as_deref();
        self.require(
            logged.is_some() && logged == expected,
            format!(
                "build {}, the run's {}",
                logged.unwrap_or("(not logged)"),
                expected.unwrap_or("unknown")
            ),
        );
        self.require(
            !events
                .iter()
                .any(|e| e.logged_in(STOP) && e.says("exiting on a signal")),
            "not ended by a signal (a way out, not the run's own end)".to_owned(),
        );
        if expect.end == RunEnd::Binding {
            self.require(
                events
                    .iter()
                    .any(|e| e.logged_in(ACTIONS) && e.says(EXIT_BINDING)),
                "ended by the exit binding (Mod+Shift+E twice)".to_owned(),
            );
        }
        let summary = events
            .iter()
            .rev()
            .find(|e| e.logged_in(STOP) && e.says("exit"));
        match summary {
            // `--tty-check` ends before a session would, and a KILL ends a run without one.
            None if expect.kind == RunKind::Check || expect.end == RunEnd::Killed => {}
            None => self.require(false, "exit summary: none".to_owned()),
            Some(e) => self.require(
                e.field("status") == files.exit_code.as_deref()
                    && e.field("gpu") == Some("idle")
                    && e.field("census") == Some("ok")
                    && e.field("validation_errors") == Some("0")
                    // Logs from before CP5 have no device field.
                    && e.field("device") != Some("kept"),
                format!("exit summary: {}", e.text),
            ),
        }
    }

    /// The WARN and ERROR lines outside the allowlist, the needs_sync errors and the panics.
    fn check_log(&mut self, log: &str, events: &[LogEvent<'_>], run: &str) {
        let screened = allowlist::screen(events, run);
        self.require_with(
            screened.unexpected.is_empty(),
            format!(
                "WARN and ERROR outside the allowlist: {}",
                screened.unexpected.len()
            ),
            screened.unexpected.iter().map(|e| e.line.to_owned()),
        );
        for (what, count) in &screened.allowed {
            self.note(format!("allowed: {count}x {what}"));
        }
        let needs_sync = events
            .iter()
            .filter(|e| e.level == Level::Error && e.logged_in(DRM_OUTPUT) && e.says(NEEDS_SYNC))
            .count();
        self.require(needs_sync == 0, format!("needs_sync errors: {needs_sync}"));
        let panics: Vec<&str> = log.lines().filter(|l| l.contains("panicked at")).collect();
        self.require_with(
            panics.is_empty(),
            format!("panics: {}", panics.len()),
            panics.iter().map(|&l| l.to_owned()),
        );
    }

    /// The fencing and the scanout format (plan 8.3, the format), of every chain: M2's runs
    /// make one per head. A head driven with the implicit modifier (the designed retry, M2
    /// plan 3.22) scans out what the driver chose, which the stage does not name.
    fn check_format(&mut self, events: &[LogEvent<'_>], heads: &HeadEvents, expect: &Expectations) {
        let fencing: Vec<&str> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("fencing"))
            .map(|e| e.field("supported").unwrap_or("?"))
            .collect();
        let text = match fencing.as_slice() {
            [] => "fencing supported=(not logged)".to_owned(),
            [one] => format!("fencing supported={one}"),
            all if all.iter().all(|&f| f == "true") => {
                format!("fencing supported=true on each of {} chains", all.len())
            }
            all => format!("fencing supported={}", all.join(", ")),
        };
        self.require(
            !fencing.is_empty() && fencing.iter().all(|&f| f == "true"),
            text,
        );
        let scanouts: Vec<&LogEvent<'_>> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("scanout buffer"))
            .collect();
        let Some(scanout) = scanouts.first() else {
            self.require(false, "scanout buffer: none".to_owned());
            return;
        };
        let modifier_of = |e: &LogEvent<'_>| {
            e.field("modifier")
                .and_then(|written| written.strip_prefix("0x"))
                .and_then(|hex| u64::from_str_radix(hex, 16).ok())
        };
        let written = scanout.field("modifier").unwrap_or("?");
        let modifier = modifier_of(scanout);
        let allowed: Vec<&str> = expect.modifiers.iter().map(|&m| modifier_name(m)).collect();
        let others = scanouts
            .iter()
            .skip(1)
            .filter(|e| (e.field("fourcc"), modifier_of(e)) != (scanout.field("fourcc"), modifier))
            .count();
        let mut text = format!(
            "scanout buffer {} {} ({written}); the run's --modifiers stage allows {}",
            scanout.field("fourcc").unwrap_or("?"),
            modifier.map_or("?", modifier_name),
            allowed.join(", ")
        );
        if scanouts.len() > 1 {
            text += &format!(
                "; {} scanout buffers, {others} of them another",
                scanouts.len()
            );
        }
        let outside = scanouts
            .iter()
            .filter(|e| !modifier_of(e).is_some_and(|m| expect.modifiers.contains(&m)))
            .count();
        let implicit = heads
            .driven
            .iter()
            .filter(|d| d.modifiers == "Implicit")
            .count();
        if implicit > 0 {
            text += &format!(
                "; {implicit} heads with the implicit modifier, {outside} outside the stage"
            );
        }
        self.require(outside <= implicit, text);
    }

    /// The heads of an M2 run (m2-plan 3.21, 3.22): at `--tty-check`, the monitor of each
    /// expected head with the `[[output]]` that applies to it; else the heads driven, each
    /// in its expected mode, none refused, and the retries with implicit modifiers.
    fn check_heads(&mut self, heads: &HeadEvents, expected: &[HeadMode], kind: RunKind) {
        let mut wanted: Vec<&str> = expected.iter().map(|h| h.connector).collect();
        wanted.sort_unstable();
        if kind == RunKind::Check {
            let mut named: Vec<&str> = heads
                .identities
                .iter()
                .map(|i| i.connector.as_str())
                .collect();
            named.sort_unstable();
            let monitors: Vec<String> = heads
                .identities
                .iter()
                .map(|i| {
                    let profile = i
                        .profile
                        .map_or("no [[output]]".to_owned(), |n| format!("[[output]] {n}"));
                    format!("{} {} {} {profile}", i.connector, i.make, i.model)
                })
                .collect();
            let passed = named == wanted && heads.identities.iter().all(|i| i.profile.is_some());
            let mut text = format!("monitors: {}", listed(monitors.iter()));
            if !passed {
                text += &format!(
                    " (expected {}, each with its [[output]])",
                    wanted.join(", ")
                );
            }
            self.require(passed, text);
            return;
        }
        let in_mode = |d: &heads::Driven| {
            expected.iter().any(|h| {
                h.connector == d.connector
                    && (h.width, h.height) == (d.width, d.height)
                    && [Some(h.refresh_hz), h.hdr_refresh_hz]
                        .into_iter()
                        .flatten()
                        .any(|hz| d.refresh_mhz.abs_diff(hz * 1000) <= REFRESH_TOLERANCE_MHZ)
            })
        };
        let mut driven: Vec<&str> = heads.driven.iter().map(|d| d.connector.as_str()).collect();
        driven.sort_unstable();
        driven.dedup();
        let as_expected = driven == wanted && heads.driven.iter().all(in_mode);
        let mut text = format!(
            "heads driven: {}",
            listed(heads.driven.iter().map(heads::Driven::named))
        );
        if !as_expected {
            let modes: Vec<String> = expected
                .iter()
                .map(|h| format!("{} {}x{}@{}", h.connector, h.width, h.height, h.refresh_hz))
                .collect();
            text += &format!(" (expected {})", modes.join(", "));
        }
        self.require(as_expected, text);
        self.require_with(
            heads.refused.is_empty(),
            format!(
                "heads refused: {}",
                if heads.refused.is_empty() {
                    "none".to_owned()
                } else {
                    heads.refused.len().to_string()
                }
            ),
            heads.refused.iter().cloned(),
        );
        if !heads.implicit_retries.is_empty() {
            self.note(format!(
                "implicit retries: {}",
                heads.implicit_retries.join(", ")
            ));
        }
        if !heads.turned_off.is_empty() {
            self.note(format!("heads turned off: {}", heads.turned_off.join(", ")));
        }
    }

    /// The frames' IN_FENCE, GPU and flips (plan 8.3, IN_FENCE and the flips), of each head
    /// on its own: M2's heads write one stats file, each line naming its head's output (its
    /// checks are named after it), and an M2 run has frames of each head it expects. Returns
    /// the heads' table of flips and misses (empty without stats).
    fn check_frames(
        &mut self,
        stats: Option<&str>,
        session: &SessionEvents,
        outputs_events: &OutputEvents,
        expect: &Expectations,
    ) -> Baseline {
        let lines = match stats.map(stats_log::parse_tty) {
            None => {
                self.require(false, "stats.log: none".to_owned());
                return Baseline::default();
            }
            Some(Err(e)) => {
                self.require(false, format!("stats.log: {e}"));
                return Baseline::default();
            }
            Some(Ok(lines)) => lines,
        };
        let mut outputs: BTreeMap<Option<String>, Vec<TtyFrameLine>> = BTreeMap::new();
        for line in lines {
            outputs.entry(line.output.clone()).or_default().push(line);
        }
        if let Some(heads) = expect.heads {
            let mut wanted: Vec<&str> = heads.iter().map(|h| h.connector).collect();
            wanted.sort_unstable();
            let found: Vec<&str> = outputs.keys().filter_map(Option::as_deref).collect();
            let mut text = format!("frames of each head: {}", listed(found.iter()));
            if found != wanted {
                text += &format!(" (expected {})", wanted.join(", "));
            }
            self.require(found == wanted, text);
        }
        if outputs.is_empty() {
            outputs.insert(None, Vec::new());
        }
        let mut pending = 0;
        let mut modeset_flips: Vec<(&str, Vec<(u64, u64)>)> = Vec::new();
        let mut table = Baseline::default();
        for (output, lines) in &outputs {
            let abandoned = outputs_events
                .wakes
                .iter()
                .flat_map(|w| &w.abandoned_flips)
                .filter(|head| Some(head.as_str()) == output.as_deref())
                .count();
            let head =
                self.check_output_frames(output.as_deref(), lines, session, abandoned, expect);
            table.add(output.as_deref(), lines, &head);
            pending += head.flips.pending;
            modeset_flips.push((output.as_deref().unwrap_or(""), head.flips.modeset_flips));
        }
        if expect.missed == Missed::NoneOfKokewms {
            self.require_with(
                table.compositor_misses() == 0,
                table.summary(),
                table.misses_table(),
            );
            self.require(
                table.due_flips() > 0,
                format!(
                    "due flips on all heads {} (at least 1: kokeWM's 0 misses mean nothing \
                     without them)",
                    table.due_flips()
                ),
            );
            let (unclassified, without_window) = table.uncertain_misses();
            if unclassified + without_window > 0 {
                self.note(format!(
                    "missed vblanks the split cannot tell apart (m3-plan 7.1; read their \
                     stats.log lines): unclassified {unclassified}, without a GPU time in their \
                     window {without_window}"
                ));
            }
        } else {
            self.note_with(table.summary(), table.misses_table());
        }
        self.note_with(baseline::TIMES_TABLE.to_owned(), table.times_table());
        self.note_with(
            baseline::SHOWN_TABLE.to_owned(),
            table.shown_table().into_iter().chain(table.start_reasons()),
        );
        if let Some(head) = expect.shm_load {
            let lines = outputs
                .get(&Some(head.to_owned()))
                .map_or(&[][..], Vec::as_slice);
            let mut load = Baseline::default();
            load.add(
                Some(head),
                &baseline::last(lines, SHM_LOAD_SPAN),
                &HeadFlips::default(),
            );
            self.note_with(
                format!(
                    "{head}'s frames of the run's last {} s, the flood of seq in its fullscreen \
                     foot (m3-plan 7.1; 2.1 の 4 reads their render-commit p99: at most 2.5–3 \
                     ms), ms (p50/p99)",
                    SHM_LOAD_SPAN.as_secs()
                ),
                load.times_table(),
            );
        }
        // A head that shows nothing but its first frames may never commit one the GPU has not
        // completed; the heads together must.
        if outputs.keys().any(Option::is_some) {
            self.require(
                pending > 0,
                format!("in_fence pending on the heads together: {pending} (at least 1)"),
            );
        }
        if expect.heads.is_some() {
            self.note_latencies(&modeset_flips, session, expect.modesets);
        }
        table
    }

    /// How long the heads took to show a frame again (M2's runs): after each resume, from the
    /// seat's activation to the slowest head's first flip (when the heads' modesets are the
    /// start's and the resumes'); else each head's modesets from their render to their flip
    /// (power-ons, wakes, monitors that came).
    fn note_latencies(
        &mut self,
        modeset_flips: &[(&str, Vec<(u64, u64)>)],
        session: &SessionEvents,
        modesets: Modesets,
    ) {
        match modesets {
            Modesets::AtResumes if !session.resumes.is_empty() => {
                let heads: Vec<(&str, &[(u64, u64)])> = modeset_flips
                    .iter()
                    .map(|(head, flips)| (*head, flips.as_slice()))
                    .collect();
                let latencies = latency::resume_latencies(&session.resumes, &heads);
                let totals: Vec<f64> = latencies.iter().filter_map(|l| l.total_ms()).collect();
                self.note_with(
                    format!(
                        "resume latency (the seat's activation to the slowest head's first \
                         flip): {}",
                        latency::spread(&totals)
                            .map_or("no resume with both times".to_owned(), |s| s.to_string())
                    ),
                    latencies.iter().map(ToString::to_string),
                );
            }
            Modesets::AtResumes => {}
            Modesets::AtEvents => {
                for (head, flips) in modeset_flips {
                    let ms: Vec<f64> = flips.iter().map(|&(_, ns)| ns as f64 / 1e6).collect();
                    if let Some(spread) = latency::spread(&ms) {
                        self.note(format!(
                            "{head}: modesets from their render to their flip (the start, \
                             power-ons, wakes, monitors that came): {spread}"
                        ));
                    }
                }
            }
        }
    }

    /// The checks of [`Self::check_frames`] of the frames `lines` (in `seq` order) of one
    /// head, its output named if several heads wrote the stats: its flips and the causes of
    /// its misses, for how many of its commits had a pending IN_FENCE (needed of a head
    /// alone) and the baseline.
    fn check_output_frames(
        &mut self,
        output: Option<&str>,
        lines: &[TtyFrameLine],
        session: &SessionEvents,
        abandoned: usize,
        expect: &Expectations,
    ) -> HeadFlips {
        let named = |text: String| match output {
            Some(output) => format!("{output}: {text}"),
            None => text,
        };
        let head = baseline::head_flips(lines, &session.resumes, expect.modesets);
        let (f, causes, driven) = (&head.flips, &head.causes, head.driven);
        if driven > 1 {
            self.note(named(format!(
                "driven {driven} times (a monitor that went and came): their frames together"
            )));
        }
        self.require(
            f.submitted >= expect.min_submitted,
            named(format!(
                "submitted {} (at least {})",
                f.submitted, expect.min_submitted
            )),
        );
        let mut in_fence = format!(
            "in_fence pending {}, signaled {}, implicit {}",
            f.pending,
            f.signaled,
            counted(&f.implicit)
        );
        if !f.without_in_fence.is_empty() {
            in_fence += &format!(", none {}", counted(&f.without_in_fence));
        }
        self.require(
            (output.is_some() || f.pending > 0)
                && f.implicit.is_empty()
                && f.without_in_fence.is_empty(),
            named(in_fence),
        );
        self.require(
            f.gpu_not_done.is_empty(),
            named(format!("gpu_done=0: {}", counted(&f.gpu_not_done))),
        );
        // A flip pending across a suspend may never come: kokewm abandons it (M2 O6).
        let mut missing = format!("flips that never came: {}", counted(&f.missing));
        if abandoned > 0 {
            missing += &format!(" ({abandoned} abandoned after a suspend may be)");
        }
        self.require(f.missing.len() <= abandoned, named(missing));
        self.require(
            f.without_vblank_seq.is_empty(),
            named(format!(
                "flips without vblank_seq: {}",
                counted(&f.without_vblank_seq)
            )),
        );
        self.require(
            f.not_increasing.is_empty(),
            named(format!(
                "vblank_seq not increasing: {}",
                counted(&f.not_increasing)
            )),
        );
        self.require(
            f.before_commit.is_empty(),
            named(format!(
                "flips before their commit returned (modesets left out): {}",
                counted(&f.before_commit)
            )),
        );
        // An HDR switch's retry of a refused first frame (M1b T3: `reset_state`, then the
        // frame again) is no modeset: Smithay's `reset_state` reads the CRTC back from the
        // kernel, which within the session holds what Smithay committed, so no commit is
        // pending and the frame goes out as a page flip (S4's hdr-rollback).
        let resumes = session.resumes.len();
        match expect.modesets {
            Modesets::AtResumes => self.require(
                f.modesets.len() == 1 + resumes && f.modesets_flipped == f.modesets.len(),
                named(format!(
                    "modesets {}, {} flipped; expected {} for {resumes} resumes",
                    counted(&f.modesets),
                    f.modesets_flipped,
                    1 + resumes
                )),
            ),
            // Each power-on, wake and monitor that came drives the head anew.
            Modesets::AtEvents => self.note(named(format!(
                "modesets {}, {} flipped (the start, resumes, power-ons, wakes, monitors that \
                 came)",
                counted(&f.modesets),
                f.modesets_flipped
            ))),
        }
        let target = match expect.missed {
            Missed::Noted | Missed::UnderOnePercent | Missed::NoneOfKokewms => "target under 1 %",
            Missed::Zero => "target 0",
        };
        let mut missed = format!(
            "missed vblanks {} of {} due flips ({:.2} %; {target})",
            f.missed.len(),
            f.due.len(),
            100.0 * f.missed_share()
        );
        if let Some((seq, step)) = f.largest_due_step {
            missed += &format!("; the largest vblank step of a due flip {step} (seq {seq})");
        }
        if matches!(expect.missed, Missed::Noted | Missed::NoneOfKokewms) {
            self.note(named(missed));
        } else {
            // Without due flips the share would pass by itself.
            let may_be_due = f.submitted.saturating_sub(f.modesets.len());
            self.require(
                f.due.len() * 10 >= may_be_due * 9,
                named(format!(
                    "due flips {} of {may_be_due} submitted frames other than modesets \
                     (at least 90 %)",
                    f.due.len()
                )),
            );
            let within = match expect.missed {
                Missed::Zero => f.missed.is_empty(),
                _ => f.missed_share() < 0.01,
            };
            self.require(within, named(missed));
        }
        if !f.missed.is_empty() {
            self.note(named(misses_by_cause(causes)));
        }
        if let Some((seq, nanos)) = f.slowest_flip {
            self.note(named(format!(
                "the slowest flip after its commit (modesets left out): {:.3} ms (seq {seq})",
                Duration::from_nanos(nanos).as_secs_f64() * 1000.0
            )));
        }
        head
    }

    /// The pauses, resumes and VT switches (plan 8.3, the session): kokewm's own round trips
    /// exactly, or the user's by the VT binding (M2's sessions), at least so many, each
    /// resume with an unchanged census.
    fn check_session(&mut self, session: &SessionEvents, expect: &Expectations) {
        let resumes = session.resumes.len();
        let trips = format!(
            "round trips: {} VT switches, {} pauses, {resumes} resumes",
            session.switches, session.pauses,
        );
        let census_after = match expect.round_trips {
            RoundTrips::Exactly(0) => {
                if session.switches + session.pauses + resumes > 0 {
                    self.note(trips);
                }
                None
            }
            RoundTrips::Exactly(n) => {
                self.require(
                    session.switches == n && session.pauses == n && resumes == n,
                    format!("{trips} (expected {n} each)"),
                );
                Some(n)
            }
            RoundTrips::AtLeast(n) => {
                self.require(
                    session.pauses == resumes && resumes >= n,
                    format!("{trips} (at least {n})"),
                );
                (resumes > 0).then_some(resumes)
            }
        };
        if let Some(n) = census_after {
            let census = if session.census_changes.is_empty() {
                "none".to_owned()
            } else {
                session.census_changes.join(", ")
            };
            self.require(
                session.census_changes.len() == n
                    && session.census_changes.iter().all(|c| c == "[]"),
                format!("census after resume: {census}"),
            );
        }
        if census_after.is_some() || session.refusals > 0 {
            self.require(
                session.refusals_without_a_pause == 0,
                format!(
                    "KMS refusals without a pause after them: {} of {}",
                    session.refusals_without_a_pause, session.refusals
                ),
            );
        }
        if session.other_activations > 0 {
            self.note(format!(
                "activations without a pause before them: {}",
                session.other_activations
            ));
        }
    }

    /// The connector color of an M1b run (M1b plan 7): what the start found, what each write
    /// read back, the switches, the restore at the exit, and the depth of the scanout
    /// buffers.
    fn check_color(
        &mut self,
        events: &[LogEvent<'_>],
        color: &ColorEvents,
        expected: &ColorExpectations,
    ) {
        let found = color.found_max_bpc.as_deref().unwrap_or("(not logged)");
        if expected.finds_leftover {
            self.require(
                found == "10",
                format!("the start found max bpc {found} (expected 10: what leftover-make left)"),
            );
        } else {
            self.note(format!("the start found max bpc {found}"));
        }

        let sequence = color.sequence();
        let named = |shown: &Option<Shown>| shown.map_or("other".to_owned(), |s| s.to_string());
        self.require_with(
            sequence
                .iter()
                .copied()
                .eq(expected.written.iter().copied().map(Some)),
            format!(
                "connector color written: {} (expected {})",
                listed(sequence.iter().map(named)),
                listed(expected.written.iter())
            ),
            color
                .written
                .iter()
                .filter(|w| w.shown.is_none())
                .map(|w| w.line.clone()),
        );

        // The writes' sequence leaves repeats out: an activation that writes nothing passes
        // it, and so would one writing what the output showed before the pause.
        if let Some(again) = expected.at_resumes {
            let at_resumes = color
                .resumes
                .iter()
                .map(|w| w.as_ref().map_or("nothing".to_owned(), |w| named(&w.shown)));
            self.require(
                !color.resumes.is_empty()
                    && color
                        .resumes
                        .iter()
                        .all(|w| w.as_ref().is_some_and(|w| w.shown == Some(again))),
                format!(
                    "connector color at each resume: {} (expected {again} at each)",
                    listed(at_resumes)
                ),
            );
        }

        self.require(
            color.switches == expected.switches,
            format!(
                "HDR switches: {} (expected {})",
                listed(color.switches.iter()),
                listed(expected.switches.iter())
            ),
        );

        let restore: &[Restore] = match expected.exit {
            ColorExit::Restored => &[Restore::Ok],
            ColorExit::AlreadySdr | ColorExit::LeftInHdr => &[],
        };
        self.require(
            color.restores == restore,
            format!(
                "color restore at the exit: {} (expected {})",
                listed(color.restores.iter()),
                listed(restore.iter())
            ),
        );

        let fourccs: Vec<&str> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("scanout buffer"))
            .map(|e| e.field("fourcc").unwrap_or("?"))
            .collect();
        let first = expected.written.first().map_or("?", |s| s.fourcc());
        let last = expected.exit.shown().fourcc();
        let (logged_first, logged_last) = (
            fourccs.first().copied().unwrap_or("none"),
            fourccs.last().copied().unwrap_or("none"),
        );
        self.require(
            (logged_first, logged_last) == (first, last),
            format!(
                "scanout buffers: {logged_first} first, {logged_last} last (expected {first}, \
                 {last})"
            ),
        );

        let mut vrr: Vec<&str> = Vec::new();
        for value in &color.vrr_enabled {
            if !vrr.contains(&value.as_str()) {
                vrr.push(value);
            }
        }
        self.note(format!(
            "VRR_ENABLED read back: {}",
            if vrr.is_empty() {
                "(not read)".to_owned()
            } else {
                vrr.join(", ")
            }
        ));
        // The steps of each switch (T3's line: the step times, the Apply's blocking time, the
        // first frame's path, the link status), for the reader.
        for (n, line) in (1..).zip(&color.switch_lines) {
            self.note(format!("HDR switch {n}: {line}"));
        }
    }

    /// The kernel's display errors and the machine's state after the run (plan 8.3, the state).
    fn check_host(&mut self, files: &RunFiles, own_session: bool) {
        match &files.kernel_log {
            None => self.require(false, "kernel: no kernel.log".to_owned()),
            Some(kernel) => {
                let errors: Vec<&str> = kernel.lines().filter(|l| is_display_error(l)).collect();
                self.require_with(
                    errors.is_empty(),
                    format!(
                        "kernel: {} {} with flip_done timed out, FIFO underrun or *ERROR*",
                        errors.len(),
                        if errors.len() == 1 { "line" } else { "lines" }
                    ),
                    errors.iter().map(|&l| l.to_owned()),
                );
            }
        }
        self.check_drm_debug(files);
        self.require_with(
            same(&files.state),
            "display state after the run as before it (the active VT, the connectors)".to_owned(),
            changes(&files.state),
        );
        if let Some(first) = &files.state_after_first {
            self.note_with(
                format!(
                    "display state: the first snapshot after the run differed ({})",
                    first.settling
                ),
                changes(&[files.state[0].clone(), Some(first.snapshot.clone())]),
            );
        }
        if own_session {
            if !same(&files.session) {
                self.note_with(
                    "the user session's portal and gvfs changed with it (the login's own \
                     session)"
                        .to_owned(),
                    changes(&files.session),
                );
            }
        } else {
            self.require_with(
                same(&files.session),
                "the user session's portal and gvfs after the run as before it".to_owned(),
                changes(&files.session),
            );
        }
        if let Some(cleanup) = files.cleanup.as_deref().filter(|c| !c.trim().is_empty()) {
            self.note_with(
                "the reaper ended processes left over after kokewm (cleanup.txt)".to_owned(),
                cleanup.lines().map(str::to_owned),
            );
        }
    }

    fn require(&mut self, passed: bool, text: String) {
        self.require_with(passed, text, []);
    }

    fn require_with(
        &mut self,
        passed: bool,
        text: String,
        details: impl IntoIterator<Item = String>,
    ) {
        let verdict = if passed {
            Verdict::Passed
        } else {
            Verdict::Failed
        };
        self.checks.push(Check {
            verdict,
            text,
            details: details.into_iter().collect(),
        });
    }

    fn note(&mut self, text: String) {
        self.note_with(text, []);
    }

    fn note_with(&mut self, text: String, details: impl IntoIterator<Item = String>) {
        self.checks.push(Check {
            verdict: Verdict::Note,
            text,
            details: details.into_iter().collect(),
        });
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = if self.passed() { "PASS" } else { "FAIL" };
        writeln!(f, "{}: {verdict}", self.name)?;
        for check in &self.checks {
            let mark = match check.verdict {
                Verdict::Passed => "ok",
                Verdict::Failed => "FAIL",
                Verdict::Note => "note",
            };
            writeln!(f, "  {mark:<5} {}", check.text)?;
            for detail in check.details.iter().take(MAX_DETAILS) {
                writeln!(f, "        {detail}")?;
            }
            if check.details.len() > MAX_DETAILS {
                writeln!(f, "        ({} more)", check.details.len() - MAX_DETAILS)?;
            }
        }
        Ok(())
    }
}

/// `items` listed: `SDR, HDR`, or `none`.
fn listed<T: fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

/// The note of a head's missed vblanks by cause (m3-plan 3 の 52; [`misses`]).
fn misses_by_cause(c: &misses::MissCauses) -> String {
    let mut text = format!(
        "missed vblanks by cause (m3-plan 3 の 52): late-commit {}, kokeWM's CPU {}, \
         kokeWM's GPU {}",
        counted(&c.late_commit),
        counted(&c.compositor_cpu),
        counted(&c.compositor_gpu)
    );
    if !c.window_unknown.is_empty() {
        text += &format!(
            "; no GPU time in the window of {}",
            counted(&c.window_unknown)
        );
    }
    if !c.by_estimate.is_empty() {
        text += &format!(
            "; split by their plan's estimate {}",
            counted(&c.by_estimate)
        );
    }
    text
}

/// `seqs` counted and named: `2 (seq 1, 30)`, or `0`.
fn counted(seqs: &[u64]) -> String {
    if seqs.is_empty() {
        return "0".to_owned();
    }
    let named: Vec<String> = seqs.iter().take(MAX_DETAILS).map(u64::to_string).collect();
    let more = if seqs.len() > MAX_DETAILS {
        ", ..."
    } else {
        ""
    };
    format!("{} (seq {}{more})", seqs.len(), named.join(", "))
}

/// Whether a kernel log line tells of a display error: a flip that did not complete, an
/// underrun of the display engine, or a driver error.
fn is_display_error(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    ["flip_done timed out", "fifo underrun", "*error*"]
        .iter()
        .any(|error| line.contains(error))
}

/// Whether the snapshots taken before and after the run are there, and the same.
fn same(snapshots: &[Option<String>; 2]) -> bool {
    snapshots[0].is_some() && snapshots[0] == snapshots[1]
}

/// The lines that differ between the snapshots taken before and after the run.
fn changes(snapshots: &[Option<String>; 2]) -> Vec<String> {
    let [Some(before), Some(after)] = snapshots else {
        return vec!["a snapshot is missing".to_owned()];
    };
    let gone = before
        .lines()
        .filter(|l| !after.lines().any(|a| a == *l))
        .map(|l| format!("before: {l}"));
    let new = after
        .lines()
        .filter(|l| !before.lines().any(|b| b == *l))
        .map(|l| format!("after:  {l}"));
    gone.chain(new).collect()
}

/// What a run of `scripts/tty-run.sh` is and expects (plan 3, 7.4; M1b plan 7).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Expectations {
    kind: RunKind,
    /// The submitted frames it needs at least.
    min_submitted: usize,
    /// The scanout modifiers its `--modifiers` stage allows.
    modifiers: &'static [u64],
    /// The VT round trips it makes.
    round_trips: RoundTrips,
    /// How many due flips may miss their vblank.
    missed: Missed,
    end: RunEnd,
    /// What it writes to the connector (M1b); `None` for the runs of M1a, whose logs have
    /// no connector color lines.
    color: Option<ColorExpectations>,
    /// The heads it drives, each in the mode its `outputs.toml` asks (M2); `None` for the
    /// runs of M1, which drive DP-2 alone.
    heads: Option<&'static [HeadMode]>,
    /// What makes its heads modeset: the start and the resumes, or also the power-ons, wakes
    /// and monitors that came of S6a's runs.
    modesets: Modesets,
    /// What it exercises beyond the session's checks (S6).
    exercise: Exercise,
    /// What it asks of DP-2's HDR (S6a's s6-dpms and s6-hdr): M2's heads write the color of
    /// each, which M1b's `color` does not tell apart.
    hdr: Option<HdrSteps>,
    /// The GPU device losses it injects (S7a's s7a-lost) or may see (S7's GPU hang).
    losses: ExpectedLosses,
    /// The head whose frames of the run's last minute carry the shm load, noted on their own
    /// (S7a's s7a-baseline: the flood of `seq` in DP-2's fullscreen foot; m3-plan 2.1 の 4).
    shm_load: Option<&'static str>,
    /// What an S8 run checks beyond the session's (m4-plan 7.0–7.2); `None` for the others.
    s8: Option<s8::S8Run>,
    /// The row of S9 a run is (m5a-plan 7.2–7.5); `None` for the others.
    s9: Option<S9Row>,
    /// The row of S10 a run is (m5b-plan 7.1–7.3); `None` for the others.
    s10: Option<S10Row>,
    /// The row of S11 a run is (m6-plan 7.1, 7.2); `None` for the others.
    s11: Option<S11Row>,
    /// The row of the M6 acceptance a run is (judgment-log 89); `None` for the others.
    accept: Option<AcceptRow>,
    /// The run is the login's own session (S8-2, m4-plan 7.2; S10-2, m5b-plan 7.4): the portals
    /// and gvfs its apps start, and the portals the script stops after it, are its own, so the
    /// change of the user session's portal and gvfs is a note.
    own_session: bool,
}

/// How many VT round trips a run makes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum RoundTrips {
    /// Kokewm makes them itself (`--tty-vt-roundtrip`); 0 for a run without them, whose
    /// round trips (by a way out) are a note.
    Exactly(usize),
    /// The user makes them with the VT binding, at least so many.
    AtLeast(usize),
}

/// A head an M2 run drives, in the mode its `outputs.toml` asks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct HeadMode {
    connector: &'static str,
    width: i32,
    height: i32,
    /// As `outputs.toml` names it; the mode driven is within half a hertz of it.
    refresh_hz: u32,
    /// The refresh it is driven at while it shows HDR, if HDR's rule (`hdr_max_refresh_hz`)
    /// takes another (S10's s10-switch: DP-2 at 144 Hz in SDR, 60 Hz in HDR).
    hdr_refresh_hz: Option<u32>,
}

/// How many due flips may miss their vblank.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Missed {
    /// The share is a note: in the runs that do not judge it, and in every run with Vulkan
    /// validation (`--validation`: M1a's validation, and split; M1b G-R4 as the user decided
    /// on 2026-10-03).
    Noted,
    /// Fewer than 1 %, with at least 90 % of the submitted frames other than modesets due
    /// (flips600).
    UnderOnePercent,
    /// None, with as many due (M1b G-R4, judged without Vulkan validation: hdr-pattern).
    Zero,
    /// The share is a note, and none of kokeWM's own on all heads together: its CPU's and its
    /// GPU's (m3-plan 3 の 52; S7a's s7a-baseline, 2.1 の 9). The late-commits are counted.
    NoneOfKokewms,
}

/// How kokewm ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum RunEnd {
    /// By itself: exit code 0 and the exit summary.
    Exits,
    /// KILLed at its limit on purpose (leftover-make): 137, without an exit summary.
    Killed,
    /// By the exit binding, Mod+Shift+E pressed twice (M2's sessions): exit code 0 and the
    /// exit summary.
    Binding,
}

impl RunEnd {
    fn exit_code(self) -> &'static str {
        match self {
            Self::Exits | Self::Binding => "0",
            Self::Killed => "137",
        }
    }
}

/// What an M1b run writes to the connector (M1b plan 7).
#[derive(Clone, Debug, PartialEq, Eq)]
struct ColorExpectations {
    /// Whether its start finds what leftover-make left: max bpc 10.
    finds_leftover: bool,
    /// What its writes read back, in order, each repeat left out: the start's, the
    /// switches' and their rollbacks', and the restore's at the exit.
    written: &'static [Shown],
    /// The switches it asks for (`--tty-hdr-toggle`).
    switches: &'static [Switch],
    exit: ColorExit,
    /// What each resume writes again, for the runs with VT round trips: the whole desired
    /// state (plan 3), written by the activation before `session activated`.
    at_resumes: Option<Shown>,
}

/// What the connector shows when kokewm exits.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ColorExit {
    /// HDR, which the guard puts back to the SDR default (`color restore ok`).
    Restored,
    /// SDR: nothing to restore.
    AlreadySdr,
    /// HDR, left by a KILL: no restore.
    LeftInHdr,
}

impl ColorExit {
    /// What the output shows until the exit.
    fn shown(self) -> Shown {
        match self {
            Self::AlreadySdr => Shown::Sdr,
            Self::Restored | Self::LeftInHdr => Shown::Hdr,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum RunKind {
    /// `--tty-check`: no frame, no exit summary, the screen unchanged.
    Check,
    /// kokewm presents frames.
    Frames,
    /// The HDR probe: its exit code alone; its table is read by hand.
    Probe,
    /// S9a's drm_info: its exit code and its dump (m5a-plan 7.1).
    DrmInfo,
    /// S9a's K0 probe: its exit code, the probe recorded and its pass line (m5a-plan 7.1).
    K0,
}

impl Expectations {
    /// The expectations of the run `run`, as `tty-run.sh` names it.
    fn of(run: &str) -> Result<Self, String> {
        use {ColorExit::*, Shown::*, Switch::*};
        let frames = |min_submitted| Self {
            kind: RunKind::Frames,
            min_submitted,
            modifiers: ALL,
            round_trips: RoundTrips::Exactly(0),
            missed: Missed::Noted,
            end: RunEnd::Exits,
            color: None,
            heads: None,
            modesets: Modesets::AtResumes,
            exercise: Exercise::None,
            hdr: None,
            losses: ExpectedLosses::None,
            shm_load: None,
            s8: None,
            s9: None,
            s10: None,
            s11: None,
            accept: None,
            own_session: false,
        };
        let session = |heads, round_trips| Self {
            heads: Some(heads),
            round_trips: RoundTrips::AtLeast(round_trips),
            end: RunEnd::Binding,
            ..frames(1)
        };
        // S6a's runs whose heads power off and on, wake or go and come again: each such event
        // drives a head anew.
        let events = |heads, exercise| Self {
            modesets: Modesets::AtEvents,
            exercise,
            ..session(heads, 0)
        };
        let s8 = |row| Self {
            s8: Some(S8Run { tier: Some(2), row }),
            ..session(DESK_144_HZ, 0)
        };
        let s9 = |row| Self {
            s9: Some(row),
            ..session(DESK_144_HZ, 0)
        };
        let hdr = |heads, steps| Self {
            hdr: Some(steps),
            ..session(heads, 0)
        };
        // S10 (m5b-plan 7.1–7.3): the three heads, DP-2 in HDR at 60 Hz from the start, the
        // guard's SDR at the exit; ended by the exit binding but the check and the hygiene run.
        let in_hdr = HdrSteps {
            from_the_start: true,
            kokectl: &[],
            switches: &[],
            restore: &[Restore::Ok],
        };
        let s10 = |row| Self {
            s10: Some(row),
            hdr: Some(in_hdr),
            ..session(DESK_60_HZ, 0)
        };
        // S11 (m6-plan 7.1, 7.2; m6-s11 1.1): the three heads, DP-2 at 144 Hz in SDR, but
        // s11-outputs', s11-glass' and s11-cursor's in HDR at 60 Hz from the start; ended by the
        // exit binding but the check and the hygiene run.
        let s11 = |row| Self {
            s11: Some(row),
            ..session(DESK_144_HZ, 0)
        };
        let s11_hdr = |row| Self {
            s11: Some(row),
            hdr: Some(in_hdr),
            ..session(DESK_60_HZ, 0)
        };
        // The M6 acceptance (judgment-log 89): S11's heads, DP-2 at 144 Hz in SDR; accept-check
        // ends by itself as s11-check does, the A/B and the overlay count by the exit binding.
        let accept = |row| Self {
            accept: Some(row),
            ..session(DESK_144_HZ, 0)
        };
        let colored = |min_submitted, written, switches, exit| Self {
            color: Some(ColorExpectations {
                finds_leftover: false,
                written,
                switches,
                exit,
                at_resumes: None,
            }),
            ..frames(min_submitted)
        };
        Ok(match run {
            "check" => Self {
                kind: RunKind::Check,
                ..frames(0)
            },
            "smoke" => frames(60),
            "flips600" => Self {
                missed: Missed::UnderOnePercent,
                ..frames(600)
            },
            "clients" | "validation" | "scale150" => frames(1),
            "roundtrip" => Self {
                round_trips: RoundTrips::Exactly(3),
                ..frames(1)
            },
            "hdr-probe" | "hdr-probe-commit" | "hdr-restore" => Self {
                kind: RunKind::Probe,
                ..frames(0)
            },
            // S4 (M1b plan 7). split runs with Vulkan validation (`--validation fatal`): its
            // misses are a note, as in M1a's validation run (G-R4, the user's decision of
            // 2026-10-03).
            "split" => colored(600, &[Sdr], &[], AlreadySdr),
            "delay" => colored(60, &[Sdr], &[], AlreadySdr),
            "hdr-pattern" => Self {
                missed: Missed::Zero,
                ..colored(600, &[Hdr, Sdr], &[], Restored)
            },
            // No client, cursor or moving effect, and kokewm draws only what changed: the
            // start's frame and, at each switch, a black frame and the first frame after it.
            "hdr-toggle" => colored(
                1,
                &[Sdr, Hdr, Sdr, Hdr, Sdr],
                &[Done(Hdr), Done(Sdr), Done(Hdr)],
                Restored,
            ),
            // The second switch's first frame fails (`--debug-fail-hdr-first-frame 2`): it
            // wrote SDR, and the rollback writes HDR again.
            "hdr-rollback" => colored(
                1,
                &[Sdr, Hdr, Sdr, Hdr, Sdr],
                &[Done(Hdr), RolledBack(Sdr)],
                Restored,
            ),
            // Each resume writes HDR again.
            "hdr-roundtrip" => {
                let mut trips = Self {
                    round_trips: RoundTrips::Exactly(3),
                    ..colored(1, &[Hdr, Sdr], &[], Restored)
                };
                if let Some(color) = &mut trips.color {
                    color.at_resumes = Some(Hdr);
                }
                trips
            }
            "leftover-make" => Self {
                end: RunEnd::Killed,
                ..colored(1, &[Hdr], &[], LeftInHdr)
            },
            // S5a and S5 (M2 plan 7.2, 7.3): the three heads in the modes of the session's
            // outputs.toml, the user's round trips by the VT binding, the exit binding.
            "s5a-check" => Self {
                kind: RunKind::Check,
                heads: Some(DESK_60_HZ),
                ..frames(0)
            },
            "s5a-60hz" => session(DESK_60_HZ, 1),
            "s5a-144hz" => session(DESK_144_HZ, 1),
            "s5-desk" => session(DESK_144_HZ, 3),
            "s5-x" | "s5-game" => session(DESK_144_HZ, 0),
            // S6a and S6b (M2 plan 7.5, 7.6). kokewm's own ten round trips end the first run
            // by themselves; the user makes two more with the binding.
            "s6-vt-auto" => Self {
                round_trips: RoundTrips::Exactly(10),
                end: RunEnd::Exits,
                ..session(DESK_144_HZ, 0)
            },
            "s6-vt-bind" => session(DESK_144_HZ, 2),
            "s6-suspend" => events(DESK_144_HZ, Exercise::Wakes(10)),
            "s6-suspend-lock" => events(DESK_144_HZ, Exercise::Wakes(1)),
            // Every head off and on ten times, then DP-2 alone ten times; DP-2 in HDR at 60 Hz
            // from outputs.toml, so that its color is seen back after each power-on.
            "s6-dpms" => Self {
                hdr: Some(HdrSteps {
                    from_the_start: true,
                    kokectl: &[],
                    switches: &[],
                    restore: &[Restore::Ok],
                }),
                ..events(
                    DESK_60_HZ,
                    Exercise::Power(&[("HDMI-A-2", 10), ("DP-2", 20), ("DP-4", 10)]),
                )
            },
            // DP-4's power button and the AV amplifier's power cycles move nothing; one
            // unplug of DP-4's cable moves its windows and brings them back.
            "s6-hotplug" => events(
                DESK_144_HZ,
                Exercise::Hotplug {
                    gone: &[("DP-4", 1)],
                    kept: &["HDMI-A-2"],
                },
            ),
            // scale.sh: DP-2 over 1.0 to 2.0 four times and back to 1.5, DP-4 once and back.
            "s6-scale" => Self {
                exercise: Exercise::ScaleChurn(&[("DP-2", 20), ("DP-4", 5)]),
                ..session(DESK_144_HZ, 0)
            },
            "s6-hdr-144" => hdr(
                DESK_144_HZ,
                HdrSteps {
                    from_the_start: false,
                    kokectl: &[("output DP-2 hdr on", 1, exercise::HDR_RULE)],
                    switches: &[],
                    restore: &[],
                },
            ),
            "s6-hdr-on" => hdr(
                DESK_60_HZ,
                HdrSteps {
                    from_the_start: false,
                    kokectl: &[("output DP-2 hdr on --save", 0, "")],
                    switches: &[Done(Hdr)],
                    restore: &[Restore::Ok],
                },
            ),
            // The outputs.toml s6-hdr-on saved: DP-2 at 60 Hz in HDR.
            "s6-hdr-restart" => hdr(
                DESK_60_HZ,
                HdrSteps {
                    from_the_start: true,
                    kokectl: &[("output DP-2 hdr off --save", 0, "")],
                    switches: &[Done(Sdr)],
                    restore: &[],
                },
            ),
            // Ten minutes of vkcube and a 60 fps video, ended by `--exit-after 600s` (a head
            // that shows neither may submit few frames; its pacing is the user's to look at).
            "s6-media" => Self {
                end: RunEnd::Exits,
                ..session(DESK_144_HZ, 0)
            },
            "s6-ime" => Self {
                exercise: Exercise::InputMethod,
                ..session(DESK_144_HZ, 0)
            },
            "s6-policy" => Self {
                exercise: Exercise::Policy,
                ..session(DESK_144_HZ, 0)
            },
            // S7a (m3-plan 7.1): its check names the monitors as its runs drive them.
            "s7a-check" => Self {
                kind: RunKind::Check,
                heads: Some(DESK_144_HZ),
                ..frames(0)
            },
            // Ten minutes of the session's load, ended by `--exit-after 600s`: none of kokeWM's
            // misses on all heads (2.1 の 9), and DP-2's last minute, the flood, on its own
            // (2.1 の 4).
            "s7a-baseline" | "s9a-baseline" => Self {
                missed: Missed::NoneOfKokewms,
                end: RunEnd::Exits,
                shm_load: Some("DP-2"),
                ..session(DESK_144_HZ, 0)
            },
            "s7a-lost" => Self {
                losses: ExpectedLosses::Injected(5),
                ..session(DESK_144_HZ, 0)
            },
            // fcitx5-skk in foot after Smithay's upgrade, restarted once as in s6-ime.
            "s7a-ime" => Self {
                exercise: Exercise::InputMethod,
                ..session(DESK_144_HZ, 0)
            },
            // S7's last run (m3-plan 7.2): the GPU hang from another process; kokewm rebuilds
            // a loss the driver reports (--debug-rebuild-real-loss), if one comes.
            "s7-hang" => Self {
                losses: ExpectedLosses::Real,
                ..session(DESK_144_HZ, 0)
            },
            // S8 (m4-plan 7.1, 7.2): the three heads (DP-2 at 144 Hz), the staged policy host
            // of the contract's tier 2, each run with what its row checks. s8-check ends by
            // itself, maybe before the host said hello; s8-edges goes to the desktop and back
            // and powers the heads off and on; s8-lost's user injects at least four losses.
            "s8-check" => Self {
                end: RunEnd::Exits,
                s8: Some(S8Run {
                    tier: None,
                    row: S8Row::Untried,
                }),
                ..session(DESK_144_HZ, 0)
            },
            "s8-anim" => s8(S8Row::Trials),
            "s8-snap-grid" => s8(S8Row::TrialsIfAny),
            "s8-wobbly" | "s8-decor" | "s8-groups" | "s8-alpha" | "s8-tier2" => s8(S8Row::Plain),
            "s8-edges" => Self {
                round_trips: RoundTrips::AtLeast(1),
                modesets: Modesets::AtEvents,
                ..s8(S8Row::Edges)
            },
            "s8-policy" => s8(S8Row::GiveUp),
            "s8-load" => s8(S8Row::Load),
            // S8-2 (7.2) is the login's own session.
            "s8-real" => Self {
                own_session: true,
                ..s8(S8Row::Load)
            },
            "s8-restart" => Self {
                own_session: true,
                ..s8(S8Row::Plain)
            },
            "s8-lost" => Self {
                losses: ExpectedLosses::ByHand(4),
                ..s8(S8Row::Plain)
            },
            // S9a (m5a-plan 7.1): drm_info's dump and the K0 probe, each its own kind; the
            // baseline is S7a's (above).
            "s9a-info" => Self {
                kind: RunKind::DrmInfo,
                ..frames(0)
            },
            "s9a-probe" => Self {
                kind: RunKind::K0,
                ..frames(0)
            },
            // S9 (m5a-plan 7.2–7.5): the three heads (DP-2 at 144 Hz; s9-hdr's at 60 Hz, HDR's
            // rule, switched on and off by its helper), each run with its row. The check and the
            // hygiene run end by themselves; s9-edges goes to the desktop and back and powers
            // the heads off and on; s9-lost's user injects three losses.
            "s9-check" => Self {
                end: RunEnd::Exits,
                ..s9(S9Row::Check)
            },
            "s9-hygiene" => Self {
                end: RunEnd::Exits,
                ..s9(S9Row::Hygiene)
            },
            "s9-cursor" | "s9-cursor-48" => s9(S9Row::Cursor),
            "s9-scanout" => s9(S9Row::Scanout),
            "s9-holds" => s9(S9Row::Holds),
            "s9-feedback" => s9(S9Row::Feedback),
            "s9-capture" => s9(S9Row::Capture),
            "s9-effects" => s9(S9Row::Effects),
            "s9-vrr" => s9(S9Row::Vrr),
            "s9-vrr-toggle" => s9(S9Row::VrrToggle),
            "s9-vrr-cursor" => s9(S9Row::VrrCursor),
            "s9-sched" => s9(S9Row::Sched),
            "s9-hdr" => Self {
                heads: Some(DESK_60_HZ),
                hdr: Some(HdrSteps {
                    from_the_start: false,
                    kokectl: &[
                        ("output DP-2 hdr on", 0, ""),
                        ("output DP-2 hdr off", 0, ""),
                    ],
                    switches: &[Done(Hdr), Done(Sdr)],
                    restore: &[],
                }),
                ..s9(S9Row::Hdr)
            },
            "s9-edges" => Self {
                round_trips: RoundTrips::AtLeast(1),
                modesets: Modesets::AtEvents,
                ..s9(S9Row::Edges)
            },
            "s9-config" => s9(S9Row::Config),
            "s9-lost" => Self {
                losses: ExpectedLosses::ByHand(3),
                ..s9(S9Row::Lost)
            },
            "s9-use" => s9(S9Row::Use),
            "s10-check" => Self {
                end: RunEnd::Exits,
                ..s10(S10Row::Check)
            },
            "s10-sdr" => s10(S10Row::Sdr),
            "s10-mpv" => s10(S10Row::Mpv),
            "s10-path" => s10(S10Row::Path),
            "s10-wsi" => s10(S10Row::Wsi),
            "s10-yuv" => s10(S10Row::Yuv),
            "s10-capture" => s10(S10Row::Capture),
            // From SDR at 144 Hz: on, off, toggle (HDR at 60 Hz, HDR's rule), the guard's SDR
            // at the exit.
            "s10-switch" => Self {
                heads: Some(DESK_144_HZ_HDR_60),
                hdr: Some(HdrSteps {
                    from_the_start: false,
                    kokectl: &[
                        ("output DP-2 hdr on", 0, ""),
                        ("output DP-2 hdr off", 0, ""),
                        ("output DP-2 hdr toggle", 0, ""),
                    ],
                    switches: &[Done(Hdr), Done(Sdr), Done(Hdr)],
                    restore: &[Restore::Ok],
                }),
                ..s10(S10Row::Switch)
            },
            // The user's five losses, one after a VT round trip, the fifth during the helper's
            // switch from HDR (`sh s10.sh lost switch`): it ends in SDR after the rebuild, as
            // L3's loss in the middle of the switch does, so the guard has nothing to restore.
            "s10-lost" => Self {
                losses: ExpectedLosses::ByHand(5),
                round_trips: RoundTrips::AtLeast(1),
                modesets: Modesets::AtEvents,
                hdr: Some(HdrSteps {
                    from_the_start: true,
                    kokectl: &[],
                    switches: &[Done(Sdr)],
                    restore: &[],
                }),
                ..s10(S10Row::Lost)
            },
            "s10-144" => Self {
                heads: Some(DESK_144_HZ),
                ..s10(S10Row::Rate144)
            },
            "s10-144-60" => s10(S10Row::Rate60),
            "s10-hygiene" => Self {
                end: RunEnd::Exits,
                heads: Some(DESK_144_HZ),
                hdr: None,
                ..s10(S10Row::Hygiene)
            },
            // S10-2 (7.4) is the login's own session, as S8-2's (J-3190).
            "s10-game" => Self {
                own_session: true,
                ..s10(S10Row::Game)
            },
            "s10-portal" => Self {
                own_session: true,
                ..s10(S10Row::Portal)
            },
            "s10-chromium" => Self {
                own_session: true,
                ..s10(S10Row::Chromium)
            },
            "s10-daily" => Self {
                own_session: true,
                ..s10(S10Row::Daily)
            },
            "s11-check" => Self {
                end: RunEnd::Exits,
                ..s11(S11Row::Check)
            },
            "s11-hygiene" => Self {
                end: RunEnd::Exits,
                ..s11(S11Row::Hygiene)
            },
            "s11-taskbar" => s11(S11Row::Taskbar),
            "s11-ime" => s11(S11Row::Ime),
            "s11-launcher" => s11(S11Row::Launcher),
            "s11-workspaces" => s11(S11Row::Workspaces),
            "s11-outputs" => Self {
                modesets: Modesets::AtEvents,
                ..s11_hdr(S11Row::Outputs)
            },
            "s11-power" => Self {
                modesets: Modesets::AtEvents,
                ..s11(S11Row::Power)
            },
            "s11-events" => s11(S11Row::Events),
            "s11-panel" => s11(S11Row::Panel),
            "s11-decor" => s11(S11Row::Decor),
            "s11-glass" => s11_hdr(S11Row::Glass),
            "s11-policy" => s11(S11Row::Policy),
            // The user's losses (three at least), a VT round trip, DPMS and DP-4's cable.
            "s11-edges" => Self {
                losses: ExpectedLosses::ByHand(s11::EDGES_LOSSES),
                round_trips: RoundTrips::AtLeast(1),
                modesets: Modesets::AtEvents,
                ..s11(S11Row::Edges)
            },
            "s11-cursor" => s11_hdr(S11Row::Cursor),
            // S11-2 (7.2) is the login's own session, as S10-2's.
            "s11-screenshot" => Self {
                own_session: true,
                ..s11(S11Row::Screenshot)
            },
            "s11-indicator" => Self {
                own_session: true,
                ..s11(S11Row::Indicator)
            },
            "s11-daily" => Self {
                own_session: true,
                ..s11(S11Row::Daily)
            },
            "accept-check" => Self {
                end: RunEnd::Exits,
                ..accept(AcceptRow::Check)
            },
            "accept-sched" => accept(AcceptRow::Sched),
            "accept-overlay" => accept(AcceptRow::Overlay),
            "leftover-start" => {
                let mut start = colored(1, &[Sdr], &[], AlreadySdr);
                if let Some(color) = &mut start.color {
                    color.finds_leftover = true;
                }
                start
            }
            _ => {
                let stage = run.strip_prefix("pattern-");
                let Some(&(_, modifiers)) = STAGES.iter().find(|(name, _)| Some(*name) == stage)
                else {
                    return Err(format!("{run} is no run of scripts/tty-run.sh"));
                };
                Self {
                    modifiers,
                    ..frames(60)
                }
            }
        })
    }
}

/// This machine's heads (M2 plan 1.3) in the modes of S5a's first run: all at 60 Hz.
const DESK_60_HZ: &[HeadMode] = &[
    HeadMode::new("HDMI-A-2", 1920, 1080, 60),
    HeadMode::new("DP-2", 3840, 2160, 60),
    HeadMode::new("DP-4", 1920, 1080, 60),
];

/// This machine's heads with DP-2 at 144 Hz, as the user runs them (S5a's second run, S5).
const DESK_144_HZ: &[HeadMode] = &[
    HeadMode::new("HDMI-A-2", 1920, 1080, 60),
    HeadMode::new("DP-2", 3840, 2160, 144),
    HeadMode::new("DP-4", 1920, 1080, 60),
];

/// The same with DP-2 at 60 Hz while it shows HDR (HDR's rule; S10's s10-switch).
const DESK_144_HZ_HDR_60: &[HeadMode] = &[
    HeadMode::new("HDMI-A-2", 1920, 1080, 60),
    HeadMode::new("DP-2", 3840, 2160, 144).with_hdr_refresh(60),
    HeadMode::new("DP-4", 1920, 1080, 60),
];

/// How far a driven mode's refresh may be from the one `outputs.toml` names, as kokewm
/// picks it (`profiles::ModeSpec`): "144" is 143.998 Hz.
const REFRESH_TOLERANCE_MHZ: u32 = 500;

impl HeadMode {
    const fn new(connector: &'static str, width: i32, height: i32, refresh_hz: u32) -> Self {
        Self {
            connector,
            width,
            height,
            refresh_hz,
            hdr_refresh_hz: None,
        }
    }

    /// The same driven at `hz` while it shows HDR.
    const fn with_hdr_refresh(self, hz: u32) -> Self {
        Self {
            hdr_refresh_hz: Some(hz),
            ..self
        }
    }
}

/// DRM format modifiers (uAPI values).
const LINEAR: u64 = 0;
const I915_4_TILED: u64 = 0x0100_0000_0000_0009;
const I915_4_TILED_DG2_RC_CCS: u64 = 0x0100_0000_0000_000a;
const I915_4_TILED_DG2_RC_CCS_CC: u64 = 0x0100_0000_0000_000c;

/// The modifiers of the stage `all`, the default of `--modifiers`.
const ALL: &[u64] = &[
    LINEAR,
    I915_4_TILED,
    I915_4_TILED_DG2_RC_CCS,
    I915_4_TILED_DG2_RC_CCS_CC,
];

/// The `--modifiers` stages and the modifiers each lets kokewm render into, as
/// `vk_smithay::ModifierPolicy` does.
const STAGES: [(&str, &[u64]); 4] = [
    ("linear", &[LINEAR]),
    ("tiled", &[LINEAR, I915_4_TILED]),
    ("ccs", &[LINEAR, I915_4_TILED, I915_4_TILED_DG2_RC_CCS]),
    ("all", ALL),
];

/// The name of the modifier `m`.
fn modifier_name(m: u64) -> &'static str {
    match m {
        LINEAR => "LINEAR",
        I915_4_TILED => "4_TILED",
        I915_4_TILED_DG2_RC_CCS => "4_TILED_DG2_RC_CCS",
        I915_4_TILED_DG2_RC_CCS_CC => "4_TILED_DG2_RC_CCS_CC",
        _ => "(unknown)",
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{
        Baseline, DESK_144_HZ, Exercise, Expectations, I915_4_TILED, I915_4_TILED_DG2_RC_CCS,
        I915_4_TILED_DG2_RC_CCS_CC, LINEAR, Missed, Modesets, Report, RoundTrips, RunEnd, RunKind,
        color,
    };
    use crate::artifacts::Artifacts;
    use crate::tty_report::run_dir::{RunFiles, StateAfterFirst};

    /// The variable naming the run directories of [`tty_run_report`].
    const RUN_VAR: &str = "KOKEWM_TTY_RUN";
    const STATS_VAR: &str = "KOKEWM_STATS";

    /// The report of each run directory in `KOKEWM_TTY_RUN` (separated by `:`), written to
    /// its `report.txt` and printed; fails if a run failed a check. Skipped without it, as
    /// in a run of every ignored test. Given S9's runs in the order they ran, it also prints
    /// S9's rows of the last build (m5a-plan 7.6) and writes them to `s9-summary.txt` beside
    /// the last run directory (S10's and S11's the same); given the acceptance's runs, its
    /// summary with the two defaults, `accept-summary.txt` (judgment-log 89).
    #[test]
    #[ignore = "reads the tty-run.sh run directories named by KOKEWM_TTY_RUN (plan 5.5)"]
    fn tty_run_report() {
        let Some(dirs) = std::env::var_os(RUN_VAR) else {
            eprintln!("skipped: {RUN_VAR} names no tty-run.sh run directory (several: ':')");
            return;
        };
        let mut failed = Vec::new();
        let mut rows: Vec<(String, Option<String>, bool)> = Vec::new();
        let mut accepted: Vec<super::accept::Ran> = Vec::new();
        let mut last_dir = None;
        for entry in std::env::split_paths(&dirs) {
            let dir = run_dir_of(&entry);
            let files = RunFiles::read(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
            let report = Report::of(&files).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
            rows.push((files.run.clone(), files.build.clone(), report.passed()));
            if files.run.starts_with("accept-") {
                accepted.push(super::accept::Ran {
                    run: files.run.clone(),
                    build: files.build.clone(),
                    passed: report.passed(),
                    decision: super::accept::decision(&files),
                });
            }
            last_dir = Some(dir.clone());
            let text = report.to_string();
            let path = dir.join("report.txt");
            fs::write(&path, &text)
                .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
            println!("{text}");
            if !report.passed() {
                failed.push(dir.display().to_string());
            }
        }
        let runs: Vec<(&str, Option<&str>, bool)> = rows
            .iter()
            .map(|(run, build, passed)| (run.as_str(), build.as_deref(), *passed))
            .collect();
        for session in ["s9", "s10", "s11"] {
            let prefix = format!("{session}-");
            let Some(dir) = last_dir
                .as_ref()
                .filter(|_| rows.iter().any(|(run, ..)| run.starts_with(&prefix)))
            else {
                continue;
            };
            let (text, _) = match session {
                "s9" => super::s9::session_summary(&runs),
                "s10" => super::s10::session_summary(&runs),
                _ => super::s11::session_summary(&runs),
            };
            let path = dir.with_file_name(format!("{session}-summary.txt"));
            fs::write(&path, &text)
                .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
            println!("{text}");
        }
        if let Some(dir) = last_dir.as_ref().filter(|_| !accepted.is_empty()) {
            let (text, _) = super::accept::summary(&accepted);
            let path = dir.with_file_name("accept-summary.txt");
            fs::write(&path, &text)
                .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
            println!("{text}");
        }
        assert!(failed.is_empty(), "runs that failed a check: {failed:?}");
    }

    /// The baseline (m3-plan Z14) of each stats file in `KOKEWM_STATS` (separated by `:`),
    /// such as a headless run's, which has no run directory: written to `baseline.txt` beside
    /// it and printed. Skipped without it.
    #[test]
    #[ignore = "reads the stats files named by KOKEWM_STATS (m3-plan Z14)"]
    fn stats_baseline() {
        let Some(files) = std::env::var_os(STATS_VAR) else {
            eprintln!("skipped: {STATS_VAR} names no stats file (several: ':')");
            return;
        };
        for entry in std::env::split_paths(&files) {
            let path = run_dir_of(&entry);
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            let baseline =
                Baseline::of_stats(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let out = path.with_file_name("baseline.txt");
            fs::write(&out, baseline.to_string())
                .unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
            println!("{}:\n{baseline}", path.display());
        }
    }

    /// The run directory an entry of `KOKEWM_TTY_RUN` names. A relative path is taken from
    /// the workspace root, where `tty-run.sh` writes `target/tty-runs/`, not from the
    /// package directory cargo runs the test in.
    fn run_dir_of(entry: &Path) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(entry)
    }

    #[test]
    fn a_relative_run_directory_is_taken_from_the_workspace_root() {
        assert!(
            run_dir_of(Path::new("scripts/tty-run.sh")).is_file(),
            "{}",
            run_dir_of(Path::new("scripts/tty-run.sh")).display()
        );
        let absolute = Path::new("/nonexistent/20261001-011500-smoke");
        assert_eq!(run_dir_of(absolute), absolute);
    }

    pub(super) const BUILD: &str = "0123456789ab-cdef01234567-89abcdef0123";
    const STATE: &str = "\
tty0 active: tty3
card1-DP-2 status=connected enabled=enabled
card1-DP-4 status=connected enabled=enabled
card1-HDMI-A-2 status=connected enabled=enabled
";
    const SESSION: &str = "\
/run/user/1000/doc portal fuse.portal
/run/user/1000/gvfs: not mounted
xdg-desktop-portal processes: 3
gvfsd processes: 0
";
    const KERNEL: &str = "\
[ 5321.000001] archlinux kernel: i915 0000:03:00.0: [drm] GT0: GuC firmware loaded
";
    const NEEDS_SYNC: &str = "2026-10-01T01:15:05.000000Z ERROR kokewm_core::output::drm: \
needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD";
    /// Smithay's WARN of a modeset whose TEST_ONLY commit KMS refused, with the request and
    /// the error on the lines after it.
    const MODESET_REFUSED: &str = "2026-10-01T01:15:05.000000Z  WARN \
smithay::backend::drm::surface::atomic: New screen configuration invalid!:
\tAtomicRequest { .. }
\tPermission denied (os error 13)
";

    /// kokewm's log of a run on the scanout `modifier`, with `middle` between its start and
    /// its exit summary; without the summary if `exit` is `None`.
    fn log(modifier: &str, middle: &[String], exit: Option<&str>) -> String {
        let mut lines = vec![
            format!("2026-10-01T01:15:00.000001Z  INFO kokewm: kokewm starting build={BUILD}"),
            "2026-10-01T01:15:00.010000Z  INFO kokewm_core::app::tty: seat active seat=seat0 \
             waited_ms=0"
                .to_owned(),
            "2026-10-01T01:15:00.100000Z  WARN smithay::backend::drm::device::fd: Unable to \
             become drm master, assuming unprivileged mode"
                .to_owned(),
            "2026-10-01T01:15:00.200000Z  INFO kokewm_core::app::tty: output chosen name=DP-2 \
             mode=3840x2160@60000 crtc=151 crtc_was_current=true left_off=[HDMI-A-2, DP-4]"
                .to_owned(),
            "2026-10-01T01:15:00.210000Z  INFO kokewm_core::app::tty: fencing supported=true"
                .to_owned(),
            format!(
                "2026-10-01T01:15:00.300000Z  INFO kokewm_core::output::drm::kms: scanout \
                 buffer fourcc=XR24 modifier={modifier} candidates=[\"0x0\", \
                 \"0x100000000000009\", \"0x10000000000000a\", \"0x10000000000000c\"]"
            ),
            "2026-10-01T01:15:00.400000Z  INFO kokewm_core::app::launch: started client \
             pid=4242 cmd=\"weston-simple-shm\""
                .to_owned(),
        ];
        lines.extend(middle.iter().cloned());
        if let Some(exit) = exit {
            lines.push(format!(
                "2026-10-01T01:15:20.500000Z  INFO kokewm_core::app::stop: {exit}"
            ));
        }
        lines.join("\n") + "\n"
    }

    const EXIT: &str = "exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=1";

    /// A submitted frame line of the synthetic stats, 60 Hz.
    #[derive(Clone, Debug)]
    struct Line {
        seq: u64,
        /// Whether its flip came.
        flipped: bool,
        vblank: Option<u64>,
        /// Milliseconds from the commit to the flip; below 0 if reported before the commit.
        flip_after_commit_ms: i64,
        /// Whether the flip found work.
        work: bool,
        in_fence: Option<&'static str>,
        modeset: bool,
        gpu_done: bool,
    }

    impl Line {
        /// Frame `seq`, flipped at vblank 1000 + `seq` with a pending fence, finding work.
        fn new(seq: u64) -> Self {
            Self {
                seq,
                flipped: true,
                vblank: Some(1000 + seq),
                flip_after_commit_ms: 9,
                work: true,
                in_fence: Some("pending"),
                modeset: seq == 1,
                gpu_done: true,
            }
        }

        fn text(&self) -> String {
            let t_commit = 16_000_000 * self.seq;
            let mut line = format!(
                "seq={} t_render={} t_commit={t_commit}",
                self.seq,
                t_commit - 1_000_000
            );
            if self.flipped {
                let t_frame_done = t_commit
                    .checked_add_signed(self.flip_after_commit_ms * 1_000_000)
                    .unwrap();
                line += &format!(" t_frame_done={t_frame_done} outcome=submitted");
                line += &format!(" work_at_done={} in_flight=1", u8::from(self.work));
                if let Some(vblank) = self.vblank {
                    line += &format!(" vblank_seq={vblank}");
                }
            } else {
                line += " outcome=submitted in_flight=1";
            }
            if let Some(in_fence) = self.in_fence {
                line += &format!(" in_fence={in_fence}");
            }
            if self.modeset {
                line += " modeset=1";
            }
            if self.flipped {
                line += &format!(" gpu_done={}", u8::from(self.gpu_done));
            }
            line + " wakeups=2\n"
        }
    }

    fn stats(lines: impl IntoIterator<Item = Line>) -> String {
        lines.into_iter().map(|l| l.text()).collect()
    }

    /// The lines of `frames` frames, the first a modeset, each flipped at the next vblank.
    fn frames(frames: u64) -> Vec<Line> {
        (1..=frames).map(Line::new).collect()
    }

    /// The files of a clean run `run` of `frames` frames on the scanout `modifier`.
    fn clean_with(run: &str, count: u64, modifier: &str) -> RunFiles {
        RunFiles {
            name: format!("20261001-011500-{run}"),
            run: run.to_owned(),
            not_started: None,
            exit_code: Some("0".to_owned()),
            build: Some(BUILD.to_owned()),
            clock: None,
            kokewm_log: Some(log(modifier, &[], Some(EXIT))),
            stats: Some(stats(frames(count))),
            kernel_log: Some(KERNEL.to_owned()),
            state: [Some(STATE.to_owned()), Some(STATE.to_owned())],
            state_after_first: None,
            session: [Some(SESSION.to_owned()), Some(SESSION.to_owned())],
            cleanup: Some(String::new()),
            hotplug_log: None,
            kokectl_log: None,
            census: [None, None],
            end_clock: None,
            lost_driver_exit: None,
            hang_driver_exit: None,
            hang_tool_exit: None,
            run_artifacts: None,
            load_ab: None,
            drm_debug_log: None,
            s9: Default::default(),
            s10: Default::default(),
            s11: Default::default(),
        }
    }

    /// The files of a clean run `run` of 70 frames on RC_CCS_CC.
    fn clean(run: &str) -> RunFiles {
        clean_with(run, 70, "0x10000000000000c")
    }

    /// The report's lines that failed.
    pub(super) fn failures(report: &Report) -> Vec<String> {
        report
            .to_string()
            .lines()
            .filter(|l| l.starts_with("  FAIL"))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn tty_report_passes_a_clean_run() {
        let report = Report::of(&clean("smoke")).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        assert!(text.starts_with("20261001-011500-smoke: PASS\n"), "{text}");
        for expected in [
            "  ok    exit code 0",
            "  ok    exit summary: exit status=0 gpu=idle census=ok validation_errors=0 \
             clients_terminated=1",
            BUILD,
            "  ok    submitted 70",
            "  ok    in_fence pending 70, signaled 0, implicit 0",
            "  ok    scanout buffer XR24 4_TILED_DG2_RC_CCS_CC",
            "  ok    fencing supported=true",
            "  note  missed vblanks 0 of 69 due flips (0.00 %",
            "  note  allowed: 1x WARN smithay::backend::drm::device::fd",
        ] {
            assert!(text.contains(expected), "{expected:?} in\n{text}");
        }
    }

    /// Each condition of a smoke run (plan 7.4, 8.3) fails it on its own, with a line that
    /// says why. The conditions only other runs have are tested with those runs below.
    #[test]
    fn tty_report_fails_each_broken_condition() {
        let with_stats =
            |lines: Vec<Line>| move |f: &mut RunFiles| f.stats = Some(stats(lines.clone()));
        let edit_line = |seq: u64, edit: fn(&mut Line)| {
            let mut lines = frames(70);
            edit(&mut lines[usize::try_from(seq - 1).unwrap()]);
            with_stats(lines)
        };
        let log_with = |middle: &'static str| {
            move |f: &mut RunFiles| {
                f.kokewm_log = Some(log("0x10000000000000c", &[middle.to_owned()], Some(EXIT)));
            }
        };
        let exit_with = |from: &'static str, to: &'static str| {
            move |f: &mut RunFiles| {
                let exit = EXIT.replace(from, to);
                f.kokewm_log = Some(log("0x10000000000000c", &[], Some(&exit)));
            }
        };
        type Break = Box<dyn Fn(&mut RunFiles)>;
        let cases: Vec<(&str, Break)> = vec![
            (
                "exit code 4",
                Box::new(|f| f.exit_code = Some("4".to_owned())),
            ),
            ("exit code: no exit-code", Box::new(|f| f.exit_code = None)),
            (
                "the run's other",
                Box::new(|f| f.build = Some("other".to_owned())),
            ),
            ("the run's unknown", Box::new(|f| f.build = None)),
            (
                "build (not logged), the run's unknown",
                Box::new(|f| {
                    f.build = None;
                    let log = f.kokewm_log.take().unwrap();
                    let log: Vec<&str> = log.lines().filter(|l| !l.contains("starting")).collect();
                    f.kokewm_log = Some(log.join("\n"));
                }),
            ),
            (
                "exit summary: exit status=0 gpu=idle census=failed",
                Box::new(exit_with("census=ok", "census=failed")),
            ),
            (
                "exit summary: exit status=4",
                Box::new(exit_with("status=0", "status=4")),
            ),
            (
                "exit summary: exit status=0 gpu=timed_out",
                Box::new(exit_with("gpu=idle", "gpu=timed_out")),
            ),
            (
                "clients_terminated=1 device=kept",
                Box::new(exit_with(
                    "clients_terminated=1",
                    "clients_terminated=1 device=kept",
                )),
            ),
            (
                "exit summary: exit status=0 gpu=idle census=ok validation_errors=2",
                Box::new(exit_with("validation_errors=0", "validation_errors=2")),
            ),
            (
                "exit summary: none",
                Box::new(|f| f.kokewm_log = Some(log("0x10000000000000c", &[], None))),
            ),
            (
                "not ended by a signal (a way out, not the run's own end)",
                Box::new(log_with(
                    "2026-10-01T01:15:05.000000Z  INFO kokewm_core::app::stop: exiting on a \
                     signal signal=SIGINT",
                )),
            ),
            ("kokewm.log", Box::new(|f| f.kokewm_log = None)),
            (
                "WARN and ERROR outside the allowlist: 1",
                Box::new(log_with(
                    "2026-10-01T01:15:05.000000Z  WARN kokewm_core::app::tty: flip pending \
                     for 1 s",
                )),
            ),
            (
                "WARN and ERROR outside the allowlist: 1",
                Box::new(log_with(
                    "2026-10-01T01:15:05.000000Z  WARN a-span{n=1}: kokewm_core::app::tty: \
                     flip pending for 1 s",
                )),
            ),
            (
                "WARN and ERROR outside the allowlist: 1",
                Box::new(log_with(
                    "Selected WSI platform: wayland2026-10-01T01:15:05.000000Z ERROR \
                     kokewm_core::output::drm: a flip did not complete within 12 s",
                )),
            ),
            ("needs_sync errors: 1", Box::new(log_with(NEEDS_SYNC))),
            (
                "panics: 1",
                Box::new(log_with(
                    "thread 'main' panicked at crates/kokewm-core/src/app/tty.rs:1:1:",
                )),
            ),
            (
                "fencing supported=false",
                Box::new(|f| {
                    let log = f.kokewm_log.take().unwrap();
                    f.kokewm_log = Some(log.replace("supported=true", "supported=false"));
                }),
            ),
            (
                "scanout buffer: none",
                Box::new(|f| {
                    let log = f.kokewm_log.take().unwrap();
                    let log: Vec<&str> = log.lines().filter(|l| !l.contains("scanout")).collect();
                    f.kokewm_log = Some(log.join("\n"));
                }),
            ),
            (
                "submitted 59 (at least 60)",
                Box::new(with_stats(frames(59))),
            ),
            ("stats.log: none", Box::new(|f| f.stats = None)),
            (
                "stats.log: line 1",
                Box::new(|f| f.stats = Some("seq=x\n".to_owned())),
            ),
            (
                "in_fence pending 69, signaled 0, implicit 1",
                Box::new(edit_line(5, |l| l.in_fence = Some("implicit"))),
            ),
            (
                "in_fence pending 69, signaled 0, implicit 0, none 1 (seq 5)",
                Box::new(edit_line(5, |l| l.in_fence = None)),
            ),
            (
                "in_fence pending 0, signaled 70, implicit 0",
                Box::new(with_stats(
                    frames(70)
                        .into_iter()
                        .map(|l| Line {
                            in_fence: Some("signaled"),
                            ..l
                        })
                        .collect(),
                )),
            ),
            (
                "gpu_done=0: 1 (seq 5)",
                Box::new(edit_line(5, |l| l.gpu_done = false)),
            ),
            (
                "flips that never came: 1 (seq 5)",
                Box::new(edit_line(5, |l| l.flipped = false)),
            ),
            (
                "flips without vblank_seq: 1 (seq 5)",
                Box::new(edit_line(5, |l| l.vblank = None)),
            ),
            (
                "vblank_seq not increasing: 1 (seq 5)",
                Box::new(edit_line(5, |l| l.vblank = Some(1004))),
            ),
            (
                "flips before their commit returned (modesets left out): 1 (seq 5)",
                Box::new(edit_line(5, |l| l.flip_after_commit_ms = -1)),
            ),
            (
                "WARN and ERROR outside the allowlist: 1",
                Box::new(log_with(MODESET_REFUSED)),
            ),
            (
                "KMS refusals without a pause after them: 1 of 1",
                Box::new(log_with(
                    "2026-10-01T01:15:05.000000Z  INFO kokewm_core::app::tty: KMS refused a \
                     frame while the session goes away",
                )),
            ),
            (
                "modesets 2 (seq 1, 30), 2 flipped; expected 1 for 0 resumes",
                Box::new(edit_line(30, |l| l.modeset = true)),
            ),
            (
                "kernel: 1 line with flip_done timed out, FIFO underrun or *ERROR*",
                Box::new(|f| {
                    f.kernel_log = Some(format!(
                        "{KERNEL}[ 5400.1] archlinux kernel: i915 0000:03:00.0: [drm] \
                         *ERROR* flip_done timed out\n"
                    ));
                }),
            ),
            ("kernel: no kernel.log", Box::new(|f| f.kernel_log = None)),
            (
                "display state after the run as before it",
                Box::new(|f| f.state[1] = Some(STATE.replace("tty3", "tty2"))),
            ),
            (
                "display state after the run as before it",
                Box::new(|f| {
                    let unsettled = STATE.replace("tty3", "tty2");
                    f.state[1] = Some(unsettled.clone());
                    f.state_after_first = Some(StateAfterFirst {
                        settling: "not settled after 15.0 s".to_owned(),
                        snapshot: unsettled,
                    });
                }),
            ),
            (
                "the user session's portal and gvfs after the run as before it",
                Box::new(|f| {
                    f.session[1] = Some(SESSION.replace("gvfsd processes: 0", "gvfsd processes: 1"))
                }),
            ),
            (
                "started: not started: interrupted",
                Box::new(|f| f.not_started = Some("not started: interrupted\n".to_owned())),
            ),
        ];
        let clean_report = Report::of(&clean("smoke")).unwrap();
        assert!(clean_report.passed(), "{clean_report}");
        for (expected, break_it) in cases {
            let mut files = clean("smoke");
            break_it(&mut files);
            let report = Report::of(&files).unwrap();
            let failures = failures(&report);
            assert!(!report.passed(), "{expected}: {report}");
            assert!(
                failures.iter().any(|l| l.contains(expected)),
                "{expected:?} in {failures:#?}\n{report}"
            );
            assert!(
                report
                    .to_string()
                    .starts_with("20261001-011500-smoke: FAIL\n"),
                "{report}"
            );
        }
    }

    #[test]
    fn a_check_run_needs_neither_frames_nor_the_exit_summary() {
        let files = RunFiles {
            kokewm_log: Some(log("0x10000000000000c", &[], None)),
            stats: None,
            ..clean("check")
        };
        let report = Report::of(&files).unwrap();
        assert!(report.passed(), "{report}");
        let mut unfenced = files.clone();
        unfenced.kokewm_log = Some(
            files
                .kokewm_log
                .clone()
                .unwrap()
                .replace("fencing supported=true", "fencing supported=false"),
        );
        assert!(!Report::of(&unfenced).unwrap().passed());
        let mut changed = files;
        changed.state[1] = Some(STATE.replace("enabled=enabled", "enabled=disabled"));
        assert!(
            !Report::of(&changed).unwrap().passed(),
            "the screen changed"
        );
    }

    /// A display state that was not yet back when first snapshotted after the run but then
    /// settled (S3 flips600: the AV receiver on HDMI-A-2 pulsed its hot plug while logind
    /// and fbcon gave the console back) is a note naming the lines that differed and how
    /// long it took; one that did not settle fails the run.
    #[test]
    fn a_display_state_that_settled_after_the_run_is_a_note() {
        let pulsed = STATE.replace(
            "card1-HDMI-A-2 status=connected enabled=enabled",
            "card1-HDMI-A-2 status=disconnected enabled=disabled",
        );
        let settled = RunFiles {
            state_after_first: Some(StateAfterFirst {
                settling: "settled after 2.5 s".to_owned(),
                snapshot: pulsed.clone(),
            }),
            ..clean("smoke")
        };
        let report = Report::of(&settled).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        let expected = "  ok    display state after the run as before it (the active VT, the \
                        connectors)
  note  display state: the first snapshot after the run differed (settled after 2.5 s)
        before: card1-HDMI-A-2 status=connected enabled=enabled
        after:  card1-HDMI-A-2 status=disconnected enabled=disabled
";
        assert!(text.contains(expected), "{expected}in\n{text}");

        let unsettled = RunFiles {
            state: [Some(STATE.to_owned()), Some(pulsed.clone())],
            state_after_first: Some(StateAfterFirst {
                settling: "not settled after 15.0 s".to_owned(),
                snapshot: pulsed,
            }),
            ..clean("smoke")
        };
        let report = Report::of(&unsettled).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("display state after the run as before it")),
            "{report}"
        );
        assert!(
            report
                .to_string()
                .contains("the first snapshot after the run differed (not settled after 15.0 s)"),
            "{report}"
        );
    }

    /// The scanout modifier must be one the run's `--modifiers` stage allows; GBM's choice
    /// among them is recorded, not checked (plan 7.4).
    #[test]
    fn the_scanout_modifier_is_checked_against_the_runs_stage() {
        let tiled = clean_with("pattern-tiled", 70, "0x100000000000009");
        let report = Report::of(&tiled).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report
                .to_string()
                .contains("scanout buffer XR24 4_TILED (0x100000000000009)")
        );
        let linear = clean_with("pattern-tiled", 70, "0x0");
        assert!(
            Report::of(&linear).unwrap().passed(),
            "LINEAR is in the tiled stage"
        );
        let ccs = clean_with("pattern-tiled", 70, "0x10000000000000a");
        let report = Report::of(&ccs).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("scanout buffer XR24 4_TILED_DG2_RC_CCS")),
            "{report}"
        );
    }

    /// The log of three round trips to VT 2 (plan 2.5, 2.6), and the stats of 40 frames
    /// whose frames 11, 21 and 31 are the modesets of the resumes.
    fn round_trips(census: &str) -> RunFiles {
        let (middle, stats) = round_trip_lines(census);
        RunFiles {
            kokewm_log: Some(log("0x10000000000000c", &middle, Some(EXIT))),
            stats: Some(stats),
            ..clean("roundtrip")
        }
    }

    /// The log lines of three round trips to VT 2, and the stats of 40 frames whose frames
    /// 11, 21 and 31 are the modesets of the resumes.
    fn round_trip_lines(census: &str) -> (Vec<String>, String) {
        let mut middle = Vec::new();
        for n in 1..=3 {
            middle.extend([
                format!(
                    "2026-10-01T01:1{n}:20.000000Z  INFO kokewm_core::app::tty: switching to \
                     VT vt=2 n={n}"
                ),
                format!(
                    "2026-10-01T01:1{n}:20.000500Z  WARN smithay::backend::drm::surface::atomic: \
                     New screen configuration invalid!:\n\tAtomicRequest {{ .. }}\n\tPermission \
                     denied (os error 13)\n"
                ),
                format!(
                    "2026-10-01T01:1{n}:20.001000Z  INFO kokewm_core::app::tty: KMS refused a \
                     frame while the session goes away"
                ),
                format!(
                    "2026-10-01T01:1{n}:20.002000Z  INFO kokewm_core::app::tty: session paused \
                     n={n}"
                ),
                format!(
                    "2026-10-01T01:1{n}:25.000000Z  INFO kokewm_core::app::tty: session \
                     activated n={n}"
                ),
                format!(
                    "2026-10-01T01:1{n}:27.100000Z  INFO kokewm_core::app::tty: census after \
                     resume n={n} changes={census}"
                ),
            ]);
        }
        let lines = frames(40)
            .into_iter()
            .map(|l| {
                let resumes = (l.seq - 1) / 10;
                Line {
                    vblank: Some(1000 + l.seq + 5000 * resumes),
                    modeset: l.seq % 10 == 1,
                    ..l
                }
            })
            .collect::<Vec<_>>();
        (middle, stats(lines))
    }

    #[test]
    fn a_roundtrip_run_needs_three_round_trips_with_an_unchanged_census() {
        let report = Report::of(&round_trips("[]")).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        for expected in [
            "  ok    round trips: 3 VT switches, 3 pauses, 3 resumes",
            "  ok    census after resume: [], [], []",
            "  ok    modesets 4 (seq 1, 11, 21, 31), 4 flipped",
            "  ok    KMS refusals without a pause after them: 0 of 3",
            "  ok    WARN and ERROR outside the allowlist: 0",
            "  note  allowed: 3x WARN smithay::backend::drm::surface::atomic: New screen \
             configuration invalid!:",
        ] {
            assert!(text.contains(expected), "{expected:?} in\n{text}");
        }

        let report = Report::of(&round_trips("[\"surfaces 3 -> 4\"]")).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("census after resume")),
            "{report}"
        );

        let mut two = round_trips("[]");
        let log = two.kokewm_log.take().unwrap();
        let log: Vec<&str> = log.lines().filter(|l| !l.contains("n=3")).collect();
        two.kokewm_log = Some(log.join("\n"));
        let report = Report::of(&two).unwrap();
        let failures = failures(&report);
        assert!(
            failures
                .iter()
                .any(|l| l.contains("round trips: 2 VT switches, 2 pauses, 2 resumes")),
            "{report}"
        );
        assert!(
            failures
                .iter()
                .any(|l| l.contains("expected 3 for 2 resumes")),
            "the fourth modeset has no resume: {report}"
        );
    }

    /// A failed activation at a resume that kokewm retried, and that then succeeded, is the
    /// designed retry (U2's roundtrip): the run passes, with the retry noted.
    #[test]
    fn a_roundtrip_run_notes_an_activation_retry_that_succeeded() {
        let mut run = round_trips("[]");
        let activated = "2026-10-01T01:12:25.000000Z  INFO kokewm_core::app::tty: session \
                         activated n=2";
        let retried = "2026-10-01T01:12:24.900000Z  WARN kokewm_core::app::tty: activating \
                       the KMS device failed; retrying e=DRM access error retry_in_ms=100";
        let log = run.kokewm_log.take().unwrap();
        assert!(log.contains(activated), "{log}");
        run.kokewm_log = Some(log.replace(activated, &format!("{retried}\n{activated}")));
        let report = Report::of(&run).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        for expected in [
            "  ok    WARN and ERROR outside the allowlist: 0",
            "  note  allowed: 1x WARN kokewm_core::app::tty: activating the KMS device failed; \
             retrying (",
            "  ok    round trips: 3 VT switches, 3 pauses, 3 resumes",
        ] {
            assert!(text.contains(expected), "{expected:?} in\n{text}");
        }
    }

    /// Fewer than 1 % of the due flips may miss their vblank in flips600; in the other runs
    /// the share is a note (a debug build may miss more, plan 9).
    #[test]
    fn flips600_needs_fewer_than_one_percent_missed() {
        let with_misses = |run: &str, misses: u64| {
            let lines = frames(700)
                .into_iter()
                .map(|l| Line {
                    vblank: Some(1000 + l.seq + (l.seq / 100).min(misses)),
                    ..l
                })
                .collect::<Vec<_>>();
            RunFiles {
                stats: Some(stats(lines)),
                ..clean(run)
            }
        };
        let report = Report::of(&with_misses("flips600", 6)).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report
                .to_string()
                .contains("  ok    missed vblanks 6 of 699 due flips (0.86 %; target under 1 %)")
        );
        let report = Report::of(&with_misses("flips600", 7)).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("missed vblanks 7 of 699 due flips (1.00 %")),
            "{report}"
        );
        let report = Report::of(&with_misses("smoke", 7)).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report
                .to_string()
                .contains("  note  missed vblanks 7 of 699 due flips (1.00 %")
        );
        assert!(Report::of(&with_misses("flips600", 0)).unwrap().passed());
    }

    /// Z3 (m3-plan 3 の 52): a head's misses are noted by cause. The synthetic frames render
    /// a millisecond before their commit and have no damage time or GPU time: each miss
    /// rendered in time for its vblank (a refresh of 8 ms, two of them between the flips) and
    /// committed before it, so it is the GPU's, with no GPU time in its window.
    #[test]
    fn the_misses_are_noted_by_cause() {
        let lines = frames(700)
            .into_iter()
            .map(|l| Line {
                vblank: Some(1000 + l.seq + (l.seq / 100).min(6)),
                ..l
            })
            .collect::<Vec<_>>();
        let files = RunFiles {
            stats: Some(stats(lines)),
            ..clean("flips600")
        };
        let report = Report::of(&files).unwrap();
        let seqs = "6 (seq 100, 200, 300, 400, 500, 600)";
        let expected = format!(
            "  note  missed vblanks by cause (m3-plan 3 の 52): late-commit 0, kokeWM's CPU 0, \
             kokeWM's GPU {seqs}; no GPU time in the window of {seqs}"
        );
        assert!(
            report.to_string().contains(&expected),
            "{expected}\n{report}"
        );
        let clean = Report::of(&clean("flips600")).unwrap().to_string();
        assert!(!clean.contains("by cause"), "no misses, no note:\n{clean}");
    }

    /// Z14 (m3-plan 7.1): a frames run notes its baseline, kokeWM's misses on all heads with
    /// the table of each head's misses by cause, then the table of the GPU pass times.
    #[test]
    fn a_frames_run_notes_its_baseline() {
        let report = Report::of(&clean("smoke")).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        for expected in [
            "  note  missed vblanks on all heads (m3-plan Z14, 3 の 52): kokeWM's 0 (CPU 0, GPU \
             0), late-commit 0, of 69 due flips; S7a's s7a-baseline needs kokeWM's at 0 (else \
             Z15, m3-plan 2.4)\n        head      due flips  missed  late-commit",
            "\n        all              69       0            0",
            "  note  the frames' times, ms (p50/p99; m3-plan Z3, Z14): kokeWM's CPU from \
             render to commit (shm copies included), its GPU passes\n        head      timed  \
             render-commit",
            "  note  the frames' latency to their flip, ms (p50/p95/p99; m5a-plan 2.1 の 8, 3 \
             の 20): commit to shown of the frames that are no modeset, and target to shown of \
             the planned frames (negative: seen before the target)\n        head      shown  \
             commit-shown p50/p95/p99  planned  target-shown p50/p95/p99",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    /// The stats of an M2 run on this machine's heads, DP-2's frame 5 and those after it
    /// flipped a vblank later (`damage`: frame 5's damage, ns): with the frames 16 ms apart,
    /// frame 5 renders at 79 ms and commits at 80 ms, before its due vblank at 81 ms, with no
    /// GPU time in the window (the deadline of its damage is 80 ms). Without a damage line, or
    /// one in time, the miss is kokeWM's GPU's; after 80 ms it is a late-commit.
    fn dp2_misses_frame_5(damage: Option<u64>) -> String {
        m2_stats(&["HDMI-A-2", "DP-2", "DP-4"], 0)
            .lines()
            .map(|l| {
                let Some(seq) = l
                    .strip_prefix("output=DP-2 seq=")
                    .and_then(|rest| rest.split(' ').next())
                    .and_then(|seq| seq.parse::<u64>().ok())
                    .filter(|&seq| seq >= 5)
                else {
                    return format!("{l}\n");
                };
                let mut line = l.replace(
                    &format!("vblank_seq={}", 1000 + seq),
                    &format!("vblank_seq={}", 1001 + seq),
                );
                if let Some(damage) = damage.filter(|_| seq == 5) {
                    line = line.replace(" outcome=", &format!(" t_damage={damage} outcome="));
                }
                line + "\n"
            })
            .collect()
    }

    /// m3-plan 7.1, 2.1 の 9: s7a-baseline holds kokeWM's missed vblanks on all heads (its
    /// CPU's and its GPU's, 3 の 52) to 0, and says so with the table; a late-commit is counted,
    /// not held to anything; a miss whose GPU window had no time is noted for the reader. The
    /// other runs keep the line a note.
    #[test]
    fn s7a_baseline_needs_none_of_kokewms_misses() {
        let run = |run: &str, stats: String| {
            Report::of(&RunFiles {
                stats: Some(stats),
                ..m2(run, 143_998, 0)
            })
            .unwrap()
        };
        let summary = "missed vblanks on all heads (m3-plan Z14, 3 の 52): kokeWM's";

        let clean = run("s7a-baseline", m2_stats(&["HDMI-A-2", "DP-2", "DP-4"], 0));
        let text = clean.to_string();
        assert!(clean.passed(), "{text}");
        assert!(
            text.contains(&format!(
                "  ok    {summary} 0 (CPU 0, GPU 0), late-commit 0, of 27 due flips"
            )),
            "{text}"
        );

        let gpu = run("s7a-baseline", dp2_misses_frame_5(None));
        let text = gpu.to_string();
        assert!(!gpu.passed(), "{text}");
        assert_eq!(
            failures(&gpu),
            [format!(
                "  FAIL  {summary} 1 (CPU 0, GPU 1), late-commit 0, of 27 due flips; S7a's \
                 s7a-baseline needs kokeWM's at 0 (else Z15, m3-plan 2.4)"
            )],
            "{text}"
        );
        assert!(
            text.contains(
                "  note  missed vblanks the split cannot tell apart (m3-plan 7.1; read their \
                 stats.log lines): unclassified 0, without a GPU time in their window 1"
            ),
            "{text}"
        );
        assert!(
            text.contains("  note  DP-2: missed vblanks 1 of 9 due flips"),
            "the share stays a note: {text}"
        );

        let late = run("s7a-baseline", dp2_misses_frame_5(Some(80_500_000)));
        let text = late.to_string();
        assert!(late.passed(), "{text}");
        assert!(
            text.contains(&format!(
                "  ok    {summary} 0 (CPU 0, GPU 0), late-commit 1, of 27 due flips"
            )),
            "{text}"
        );

        let other = run("s6-media", dp2_misses_frame_5(None));
        let text = other.to_string();
        assert!(other.passed(), "{text}");
        assert!(
            text.contains(&format!("  note  {summary} 1 (CPU 0, GPU 1)")),
            "{text}"
        );
        assert!(!text.contains("cannot tell apart"), "{text}");
    }

    /// Without a due flip on any head, none of kokeWM's misses would pass by itself (a wrong
    /// `work_at_done`): s7a-baseline also needs due flips on the heads together.
    #[test]
    fn s7a_baseline_needs_due_flips_for_its_zero() {
        let stats =
            m2_stats(&["HDMI-A-2", "DP-2", "DP-4"], 0).replace("work_at_done=1", "work_at_done=0");
        let report = Report::of(&RunFiles {
            stats: Some(stats),
            ..m2("s7a-baseline", 143_998, 0)
        })
        .unwrap();
        let text = report.to_string();
        assert!(!report.passed(), "{text}");
        assert!(
            failures(&report).contains(
                &"  FAIL  due flips on all heads 0 (at least 1: kokeWM's 0 misses mean nothing \
                  without them)"
                    .to_owned()
            ),
            "{text}"
        );

        let clean = Report::of(&m2("s7a-baseline", 143_998, 0)).unwrap();
        assert!(
            clean.to_string().contains(
                "  ok    due flips on all heads 27 (at least 1: kokeWM's 0 misses mean nothing \
                 without them)"
            ),
            "{clean}"
        );
    }

    /// m3-plan 7.1, 2.1 の 4: s7a-baseline's last minute floods DP-2's fullscreen foot with
    /// `seq`; the report gives DP-2's frames of the run's last 60 s their own times table
    /// (their render-commit p99 is the shm upload's), cut by `t_render`. DP-2's frames here are
    /// 10 s apart: frames 4 to 10 are within 60 s of the last, each committed 2 ms after its
    /// render (the earlier ones 9 ms).
    #[test]
    fn s7a_baseline_notes_dp2s_last_minute_on_its_own() {
        let s = 1_000_000_000_u64;
        let ms = 1_000_000_u64;
        let mut stats = m2_stats(&["HDMI-A-2", "DP-4"], 0);
        for seq in 1..=10_u64 {
            let render = seq * 10 * s;
            let commit = render + if seq >= 4 { 2 * ms } else { 9 * ms };
            stats += &format!(
                "output=DP-2 seq={seq} t_render={render} t_commit={commit} t_frame_done={} \
                 outcome=submitted work_at_done=1 in_flight=1 vblank_seq={} in_fence=pending{} \
                 gpu_done=1 gpu_upload=100000 gpu_scene=200000 gpu_backdrop=0 \
                 gpu_encode=300000 wakeups=1\n",
                commit + 5 * ms,
                1000 + seq,
                if seq == 1 { " modeset=1" } else { "" }
            );
        }
        let files = RunFiles {
            stats: Some(stats.clone()),
            ..m2("s7a-baseline", 143_998, 0)
        };
        let report = Report::of(&files).unwrap();
        let text = report.to_string();
        assert!(report.passed(), "{text}");
        let heading = "  note  DP-2's frames of the run's last 60 s, the flood of seq in its \
                       fullscreen foot (m3-plan 7.1; 2.1 の 4 reads their render-commit p99: \
                       at most 2.5–3 ms), ms (p50/p99)\n";
        let at = text
            .find(heading)
            .unwrap_or_else(|| panic!("{heading}\n{text}"));
        let table: Vec<Vec<&str>> = text[at + heading.len()..]
            .lines()
            .take(2)
            .map(|l| l.split_whitespace().collect())
            .collect();
        assert_eq!(table[0][..3], ["head", "timed", "render-commit"], "{text}");
        assert_eq!(table[1][..3], ["DP-2", "7/7", "2.000/2.000"], "{text}");

        let other = Report::of(&RunFiles {
            stats: Some(stats),
            ..m2("s6-media", 143_998, 0)
        })
        .unwrap();
        assert!(!other.to_string().contains("last 60 s"), "{other}");
    }

    /// The share of missed vblanks in flips600 means something only if most flips were due:
    /// vkcube keeps kokewm busy, so a flip that found no work is a wrong `work_at_done`.
    #[test]
    fn flips600_needs_most_flips_to_be_due() {
        let with_work = |work: fn(u64) -> bool| {
            let lines = frames(700)
                .into_iter()
                .map(|l| Line {
                    work: work(l.seq),
                    ..l
                })
                .collect::<Vec<_>>();
            RunFiles {
                stats: Some(stats(lines)),
                ..clean("flips600")
            }
        };
        let report = Report::of(&with_work(|_| true)).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report
                .to_string()
                .contains("  ok    due flips 699 of 699 submitted frames other than modesets"),
            "{report}"
        );
        let report = Report::of(&with_work(|_| false)).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("due flips 0 of 699 submitted frames other than modesets")),
            "{report}"
        );
        let report = Report::of(&with_work(|seq| seq % 10 != 0)).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report
                .to_string()
                .contains("due flips 630 of 699 submitted frames"),
            "{report}"
        );
        let report = Report::of(&with_work(|seq| seq % 10 > 1)).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("due flips 560 of 699")),
            "under 90 %: {report}"
        );
        let smoke = RunFiles {
            run: "smoke".to_owned(),
            name: "20261001-011500-smoke".to_owned(),
            ..with_work(|_| false)
        };
        assert!(
            Report::of(&smoke).unwrap().passed(),
            "an idle smoke run has nothing due"
        );
    }

    #[test]
    fn a_probe_run_is_checked_by_its_exit_code_alone() {
        let probe = RunFiles {
            kokewm_log: None,
            stats: None,
            ..clean("hdr-probe")
        };
        let report = Report::of(&probe).unwrap();
        assert!(report.passed(), "{report}");
        assert!(report.to_string().contains("  note  "), "{report}");
        let failed = RunFiles {
            exit_code: Some("3".to_owned()),
            ..probe
        };
        assert!(!Report::of(&failed).unwrap().passed());
    }

    #[test]
    fn expectations_follow_the_runs_of_tty_run() {
        for run in [
            "check",
            "smoke",
            "pattern-linear",
            "pattern-tiled",
            "pattern-ccs",
            "pattern-all",
            "flips600",
            "clients",
            "validation",
            "scale150",
            "roundtrip",
            "hdr-probe",
            "hdr-probe-commit",
            "hdr-restore",
            "split",
            "delay",
            "hdr-pattern",
            "hdr-toggle",
            "hdr-rollback",
            "hdr-roundtrip",
            "leftover-make",
            "leftover-start",
            "s5a-check",
            "s5a-60hz",
            "s5a-144hz",
            "s5-desk",
            "s5-x",
            "s5-game",
            "s6-vt-auto",
            "s6-vt-bind",
            "s6-suspend",
            "s6-suspend-lock",
            "s6-dpms",
            "s6-hotplug",
            "s6-scale",
            "s6-hdr-144",
            "s6-hdr-on",
            "s6-hdr-restart",
            "s6-media",
            "s6-ime",
            "s6-policy",
            "s7a-check",
            "s7a-baseline",
            "s7a-lost",
            "s7a-ime",
            "s10-check",
            "s10-sdr",
            "s10-mpv",
            "s10-path",
            "s10-wsi",
            "s10-hygiene",
            "s10-yuv",
            "s10-capture",
            "s10-switch",
            "s10-lost",
            "s10-144",
            "s10-144-60",
            "s10-game",
            "s10-portal",
            "s10-chromium",
            "s10-daily",
            "accept-check",
            "accept-sched",
            "accept-overlay",
        ] {
            assert!(Expectations::of(run).is_ok(), "{run}");
        }
        let hang = ["s7", "hang"].join("-");
        assert!(Expectations::of(&hang).is_ok(), "{hang}");
        for run in [
            "s3a",
            "s3",
            "pattern",
            "pattern-mc",
            "nested",
            "s4-sdr",
            "s4-hdr",
            "hdr",
            "s5a",
            "s5",
            "s6a",
            "s6b",
            "s6-vt",
            "s6-hdr",
            "s7a",
            "s9a",
            "s9-1",
            "s9-2",
            "s9-3",
            "s9-4",
            "s10-1a",
            "s10-1b",
            "s10-1c",
            "s10-2",
            "accept",
        ] {
            assert!(Expectations::of(run).is_err(), "{run}");
        }
        let stage = |run| Expectations::of(run).unwrap().modifiers;
        assert_eq!(stage("pattern-linear"), [LINEAR]);
        assert_eq!(stage("pattern-tiled"), [LINEAR, I915_4_TILED]);
        assert_eq!(
            stage("pattern-ccs"),
            [LINEAR, I915_4_TILED, I915_4_TILED_DG2_RC_CCS]
        );
        let all = [
            LINEAR,
            I915_4_TILED,
            I915_4_TILED_DG2_RC_CCS,
            I915_4_TILED_DG2_RC_CCS_CC,
        ];
        assert_eq!(stage("pattern-all"), all);
        assert_eq!(stage("smoke"), all, "without --modifiers: all");
        let e = |run| Expectations::of(run).unwrap();
        assert_eq!(e("check").kind, RunKind::Check);
        assert_eq!(e("hdr-restore").kind, RunKind::Probe);
        assert_eq!(
            (e("smoke").min_submitted, e("pattern-ccs").min_submitted),
            (60, 60)
        );
        assert_eq!(e("flips600").min_submitted, 600);
        assert_eq!(e("flips600").missed, Missed::UnderOnePercent);
        assert_eq!(e("smoke").missed, Missed::Noted);
        assert_eq!(e("roundtrip").round_trips, RoundTrips::Exactly(3));
        assert_eq!(e("clients").round_trips, RoundTrips::Exactly(0));

        // S4 (M1b plan 7): the renderer's run without Vulkan validation misses no vblank
        // (G-R4); split runs with it (`--validation fatal`) and notes its misses, as M1a's
        // validation run does (the user's decision of 2026-10-03). leftover-make is KILLed,
        // and only the M1b runs have connector color lines to check.
        assert_eq!(
            ["hdr-pattern", "split", "validation", "delay"].map(|run| e(run).missed),
            [Missed::Zero, Missed::Noted, Missed::Noted, Missed::Noted]
        );
        assert_eq!(e("leftover-make").end, RunEnd::Killed);
        assert_eq!(e("hdr-roundtrip").round_trips, RoundTrips::Exactly(3));

        // S5a and S5 (M2 plan 7.2, 7.3): the three heads, ended by the exit binding, the VT
        // round trips by the binding; the check names the monitors.
        assert_eq!(e("s5a-check").kind, RunKind::Check);
        for run in ["s5a-60hz", "s5a-144hz", "s5-desk", "s5-x", "s5-game"] {
            assert_eq!(e(run).kind, RunKind::Frames, "{run}");
            assert_eq!(e(run).end, RunEnd::Binding, "{run}");
            assert_eq!(e(run).heads.map(<[_]>::len), Some(3), "{run}");
        }
        assert_eq!(e("s5a-60hz").round_trips, RoundTrips::AtLeast(1));
        assert_eq!(e("s5-desk").round_trips, RoundTrips::AtLeast(3));
        assert_eq!(e("s5-x").round_trips, RoundTrips::AtLeast(0));
        assert!(e("smoke").heads.is_none());

        // S6a and S6b (M2 plan 7.5, 7.6): kokewm's own ten round trips end s6-vt-auto, and
        // s6-media's ten minutes; the power, wake and hotplug runs drive heads anew; DP-2's
        // HDR at 60 Hz.
        assert_eq!(e("s6-vt-auto").round_trips, RoundTrips::Exactly(10));
        assert_eq!(e("s6-vt-bind").round_trips, RoundTrips::AtLeast(2));
        for run in ["s6-vt-auto", "s6-media"] {
            assert_eq!(e(run).end, RunEnd::Exits, "{run}");
        }
        for run in ["s6-suspend", "s6-dpms", "s6-hotplug"] {
            assert_eq!(e(run).modesets, Modesets::AtEvents, "{run}");
        }
        for run in ["s6-scale", "s6-hdr-on", "s6-ime", "s6-vt-bind"] {
            assert_eq!(e(run).modesets, Modesets::AtResumes, "{run}");
            assert_eq!(e(run).end, RunEnd::Binding, "{run}");
        }
        let dp2_hz = |run| {
            e(run)
                .heads
                .and_then(|heads| heads.iter().find(|h| h.connector == "DP-2"))
                .map(|h| h.refresh_hz)
        };
        for (run, hz) in [
            ("s6-hdr-144", 144),
            ("s6-hdr-on", 60),
            ("s6-hdr-restart", 60),
            ("s6-dpms", 60),
            ("s6-media", 144),
        ] {
            assert_eq!(dp2_hz(run), Some(hz), "{run}");
        }
        assert!(e("s6-hdr-on").hdr.is_some() && e("s6-scale").hdr.is_none());
        for run in ["split", "delay", "hdr-toggle", "leftover-start"] {
            assert_eq!(e(run).kind, RunKind::Frames, "{run}");
            assert_eq!(e(run).end, RunEnd::Exits, "{run}");
            assert!(e(run).color.is_some(), "{run}");
        }
        for run in ["smoke", "roundtrip", "check", "hdr-probe-commit"] {
            assert!(e(run).color.is_none(), "{run}");
        }
        let finds_leftover = |run| e(run).color.is_some_and(|c| c.finds_leftover);
        assert!(finds_leftover("leftover-start") && !finds_leftover("leftover-make"));
        let at_resumes = |run| e(run).color.and_then(|c| c.at_resumes);
        assert_eq!(at_resumes("hdr-roundtrip"), Some(color::Shown::Hdr));
        for run in ["hdr-pattern", "hdr-toggle", "split", "leftover-make"] {
            assert_eq!(at_resumes(run), None, "{run}: no round trips");
        }

        // S7a (m3-plan 7.1): its check names the monitors at 144 Hz; s7a-baseline ends by
        // itself after ten minutes and holds kokeWM's misses on all heads to 0 (2.1 の 9), with
        // DP-2's last minute, the flood, on its own (2.1 の 4); s7a-ime restarts the input
        // method as s6-ime does.
        assert_eq!(e("s7a-check").kind, RunKind::Check);
        assert_eq!(e("s7a-check").heads, Some(DESK_144_HZ));
        assert_eq!(e("s7a-baseline").missed, Missed::NoneOfKokewms);
        assert_eq!(e("s7a-baseline").end, RunEnd::Exits);
        assert_eq!(e("s7a-baseline").shm_load, Some("DP-2"));
        assert_eq!(e("s7a-baseline").heads, Some(DESK_144_HZ));
        for run in ["s7a-lost", "s7a-ime", "s6-media", "smoke"] {
            assert_eq!(e(run).missed, Missed::Noted, "{run}");
            assert_eq!(e(run).shm_load, None, "{run}");
        }
        assert_eq!(e("s7a-ime").exercise, Exercise::InputMethod);
        assert_eq!(e("s7a-ime").end, RunEnd::Binding);
        assert_eq!(dp2_hz("s7a-ime"), Some(144));
    }

    #[test]
    fn tty_report_reads_a_run_directory() {
        let artifacts = Artifacts::new("tty_report_reads_a_run_directory");
        let dir = artifacts.path("20261001-011500-smoke");
        fs::create_dir(&dir).unwrap();
        let files = clean("smoke");
        for (name, text) in [
            ("exit-code", "0\n".to_owned()),
            (
                "start.txt",
                format!("start: x epoch=1\nuptime: 1 1\ntree: {BUILD}\n"),
            ),
            ("kokewm.log", files.kokewm_log.unwrap()),
            ("stats.log", files.stats.unwrap()),
            ("kernel.log", KERNEL.to_owned()),
            ("state-before.txt", STATE.to_owned()),
            ("state-after.txt", STATE.to_owned()),
            (
                "state-after-first.txt",
                format!("settled after 0.5 s\n{}", STATE.replace("tty3", "tty1")),
            ),
            ("session-before.txt", SESSION.to_owned()),
            ("session-after.txt", SESSION.to_owned()),
        ] {
            fs::write(dir.join(name), text).unwrap();
        }
        let report = Report::of_dir(&dir).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report.to_string().contains(
                "  note  display state: the first snapshot after the run differed (settled \
                 after 0.5 s)\n        before: tty0 active: tty3\n        after:  tty0 \
                 active: tty1\n"
            ),
            "{report}"
        );
        let not_a_run = artifacts.path("smoke");
        fs::create_dir(&not_a_run).unwrap();
        assert!(Report::of_dir(&not_a_run).is_err());
        let unknown = artifacts.path("20261001-011500-s3a");
        fs::create_dir(&unknown).unwrap();
        assert!(Report::of_dir(&unknown).is_err());
    }

    // M1b's S4 runs (plan 7): the connector color they write, and how they end.

    /// kokewm's line of the connector's color properties at its start (M1b T2), with the
    /// max bpc it found there.
    fn found(max_bpc: u8) -> String {
        format!(
            "2026-10-01T01:15:00.250000Z  INFO kokewm_core::backend::tty::kms: color properties \
             colorspace=true bt2020_rgb=true hdr_output_metadata=true max_bpc={max_bpc} \
             broadcast_rgb=\"Automatic\""
        )
    }

    /// kokewm's line of a connector color state written and read back (M1b T2): `sdr`,
    /// `hdr`, or the fields given.
    fn wrote(state: &str) -> String {
        let fields = match state {
            "sdr" => "colorspace=Default max_bpc=8",
            "hdr" => {
                "colorspace=Bt2020Rgb hdr_metadata=\"eotf=ST2084 primaries=R(0.70800,0.29200) \
                 G(0.17000,0.79700) B(0.13100,0.04600) white=(0.31270,0.32900) \
                 mastering=1107/0.1064 max_cll=1107 max_fall=972\" max_bpc=10"
            }
            fields => fields,
        };
        format!(
            "2026-10-01T01:15:00.260000Z  INFO kokewm_core::backend::tty::kms: connector color \
             {fields} vrr_enabled=false"
        )
    }

    /// The guard's restore lines at kokewm's exit (M1b T2).
    const RESTORED: &str = "2026-10-01T01:15:20.400000Z  INFO kokewm_core::app::tty: color \
                            restore ok read_back=ReadBack { state: ConnectorColorState { \
                            colorspace: Default, hdr_metadata: None, max_bpc: 8 }, vrr_enabled: \
                            Some(false) }";
    const RESTORE_SKIPPED: &str = "2026-10-01T01:15:20.400000Z  INFO kokewm_core::app::tty: \
                                   color restore skipped: session paused";
    const RESTORE_FAILED: &str = "2026-10-01T01:15:20.400000Z ERROR kokewm_core::app::tty: color \
                                  restore failed e=KMS refused the color state: Invalid \
                                  argument (os error 22)";

    /// A switch of the HDR mode in a story, from one choice to the other (`sdr`, `hdr`).
    #[derive(Copy, Clone, Debug)]
    enum Sw {
        /// Its first frame flipped.
        Done(&'static str, &'static str),
        /// KMS refused its first frame once, a page flip (no Smithay WARN: that is only on
        /// its modeset path), and kokewm's retry flipped.
        Retried(&'static str, &'static str),
        /// hdr-rollback's (`--debug-fail-hdr-first-frame`): its first frame and the retry are
        /// refused on purpose, before KMS, and it rolls back; the rollback's first frame
        /// flips (S4).
        InjectedRollback(&'static str, &'static str),
        /// As `InjectedRollback`, and KMS refused the rollback's first frame once, which
        /// kokewm retried; that retry flipped.
        InjectedRollbackRetried(&'static str, &'static str),
        /// Its black frame was refused: nothing changed.
        Abandoned(&'static str, &'static str),
    }

    /// The lines of switch `n` (T3's, as kokewm's log writes them: string values quoted, as
    /// `modifier_name="LINEAR"` in S3's logs), from its start to its end line.
    fn switch_lines(n: usize, switch: Sw) -> Vec<String> {
        let hdr = color::HDR;
        let at = |ms: u32| format!("2026-10-01T01:15:{:02}.{ms:03}000Z", 10 + n);
        let (from, to) = match switch {
            Sw::Done(from, to)
            | Sw::Retried(from, to)
            | Sw::InjectedRollback(from, to)
            | Sw::InjectedRollbackRetried(from, to)
            | Sw::Abandoned(from, to) => (from, to),
        };
        let mut lines = vec![format!(
            "{}  INFO {hdr}: color switch n={n} from=\"{from}\" to=\"{to}\"",
            at(0)
        )];
        let retry = |ms| {
            format!(
                "{}  INFO {hdr}: {} error=\"KMS rejected the frame\"",
                at(ms),
                color::FULL_STATE_RETRY
            )
        };
        let injected = || {
            [
                format!(
                    "{}  INFO {hdr}: --debug-fail-hdr-first-frame: the display refuses this \
                     switch's first frame and its retry n={n}",
                    at(200)
                ),
                format!(
                    "{}  INFO {hdr}: {} error=\"an injected refusal of the commit\"",
                    at(201),
                    color::FULL_STATE_RETRY
                ),
                format!(
                    "{}  WARN {hdr}: {} step=\"first_frame\" error=\"an injected refusal of \
                     the commit\"",
                    at(202),
                    color::STEP_FAILED
                ),
            ]
        };
        let (shows, rolled_back, first_frame) = match switch {
            Sw::Done(..) => (to, false, Some("flip")),
            Sw::Retried(..) => {
                lines.push(retry(200));
                (to, false, Some("reset_state"))
            }
            Sw::InjectedRollback(..) => {
                lines.extend(injected());
                (from, true, Some("refused"))
            }
            Sw::InjectedRollbackRetried(..) => {
                lines.extend(injected());
                lines.push(retry(400));
                (from, true, Some("refused"))
            }
            Sw::Abandoned(..) => {
                lines.push(format!(
                    "{}  WARN {hdr}: color switch abandoned: the black frame was refused",
                    at(10)
                ));
                (from, false, None)
            }
        };
        let first_frame = first_frame.map_or(String::new(), |f| {
            format!(" first_frame=\"{f}\" first_frame_ms=16.7")
        });
        lines.push(format!(
            "{}  INFO {hdr}: {} n={n} from=\"{from}\" to=\"{to}\" shows=\"{shows}\" \
             rolled_back={rolled_back} rollback_failed=false completed_on_resume=false \
             black_ms=33.1 apply_ms=121.4 set_format_ms=2.2{first_frame} link_status=\"good\" \
             vrr_enabled=false total_ms=190.5",
            at(500),
            color::SWITCH_DONE
        ));
        lines
    }

    /// kokewm's scanout buffer line of the first frame after a switch of depth.
    fn scanout(fourcc: &str) -> String {
        format!(
            "2026-10-01T01:15:10.100000Z  INFO kokewm_core::output::drm::kms: scanout buffer \
             fourcc={fourcc} modifier=0x10000000000000c"
        )
    }

    /// The color of a clean S4 run (plan 7): the max bpc its start finds, what its writes
    /// read back before the exit (the start's first), its switches (T3's lines and their
    /// targets), the fourccs of its scanout buffers, and the guard's restore line.
    #[derive(Clone)]
    struct Story {
        found_max_bpc: u8,
        writes: &'static [&'static str],
        /// What each resume's activation writes, before kokewm logs `session activated`
        /// (hdr-roundtrip's round trips; the resumes after the last write nothing).
        at_resumes: &'static [&'static str],
        switches: &'static [Sw],
        fourccs: &'static [&'static str],
        restore: Option<&'static str>,
    }

    fn story(run: &str) -> Story {
        let sdr = Story {
            found_max_bpc: 8,
            writes: &["sdr"],
            at_resumes: &[],
            switches: &[],
            fourccs: &["XR24"],
            restore: None,
        };
        let toggled = Story {
            writes: &["sdr", "hdr", "sdr", "hdr"],
            fourccs: &["XR24", "XR30", "XR24", "XR30"],
            restore: Some(RESTORED),
            ..sdr.clone()
        };
        match run {
            "split" | "delay" => sdr,
            "leftover-start" => Story {
                found_max_bpc: 10,
                ..sdr
            },
            "hdr-pattern" => Story {
                writes: &["hdr"],
                fourccs: &["XR30"],
                restore: Some(RESTORED),
                ..sdr
            },
            "hdr-roundtrip" => Story {
                writes: &["hdr"],
                at_resumes: &["hdr", "hdr", "hdr"],
                fourccs: &["XR30"],
                restore: Some(RESTORED),
                ..sdr
            },
            "leftover-make" => Story {
                writes: &["hdr"],
                fourccs: &["XR30"],
                ..sdr
            },
            "hdr-toggle" => Story {
                switches: &[
                    Sw::Done("sdr", "hdr"),
                    Sw::Done("hdr", "sdr"),
                    Sw::Done("sdr", "hdr"),
                ],
                ..toggled
            },
            // The switch back to SDR writes SDR, its first frame fails, and the rollback
            // writes HDR again.
            "hdr-rollback" => Story {
                switches: &[Sw::Done("sdr", "hdr"), Sw::InjectedRollback("hdr", "sdr")],
                ..toggled
            },
            _ => panic!("no S4 run {run}"),
        }
    }

    /// The files of a clean S4 run `run` of 700 frames with the color of `story`;
    /// hdr-roundtrip makes its three round trips, and leftover-make is KILLed (137, no exit
    /// summary).
    fn s4_with(run: &str, story: &Story) -> RunFiles {
        let base = clean_with(run, 700, "0x10000000000000c");
        let mut middle = vec![found(story.found_max_bpc)];
        middle.extend(story.writes.iter().map(|state| wrote(state)));
        let stats = if run == "hdr-roundtrip" {
            let (round_trips, stats) = round_trip_lines("[]");
            let mut at_resumes = story.at_resumes.iter();
            for line in round_trips {
                if line.contains("session activated") {
                    middle.extend(at_resumes.next().map(|state| wrote(state)));
                }
                middle.push(line);
            }
            Some(stats)
        } else {
            base.stats.clone()
        };
        for (n, &switch) in (1..).zip(story.switches) {
            middle.extend(switch_lines(n, switch));
        }
        middle.extend(story.fourccs.iter().skip(1).map(|fourcc| scanout(fourcc)));
        if let Some(restore) = story.restore {
            middle.push(wrote("sdr"));
            middle.push(restore.to_owned());
        }
        let killed = run == "leftover-make";
        let log = log("0x10000000000000c", &middle, (!killed).then_some(EXIT)).replacen(
            "fourcc=XR24",
            &format!("fourcc={}", story.fourccs[0]),
            1,
        );
        RunFiles {
            exit_code: Some(if killed { "137" } else { "0" }.to_owned()),
            kokewm_log: Some(log),
            stats,
            ..base
        }
    }

    fn s4(run: &str) -> RunFiles {
        s4_with(run, &story(run))
    }

    /// Each S4 run passes with the connector color its row of plan 7 expects: what its
    /// writes read back, its switches, the restore at its exit and its scanout buffers.
    #[test]
    fn the_s4_runs_pass_with_the_color_they_expect() {
        let none = "  ok    HDR switches: none (expected none)";
        let no_restore = "  ok    color restore at the exit: none (expected none)";
        let restored = "  ok    color restore at the exit: ok (expected ok)";
        let sdr_buffers = "  ok    scanout buffers: XR24 first, XR24 last (expected XR24, XR24)";
        let hdr_buffers = "  ok    scanout buffers: XR30 first, XR30 last (expected XR30, XR30)";
        let found_sdr = "  note  the start found max bpc 8";
        let vrr = "  note  VRR_ENABLED read back: false";
        let no_miss = "  ok    missed vblanks 0 of 699 due flips (0.00 %; target 0)";
        let noted = "  note  missed vblanks 0 of 699 due flips (0.00 %; target under 1 %)";
        let toggled = [
            "  ok    connector color written: SDR, HDR, SDR, HDR, SDR (expected SDR, HDR, SDR, \
             HDR, SDR)",
            restored,
            "  ok    scanout buffers: XR24 first, XR30 last (expected XR24, XR30)",
            found_sdr,
        ];
        let cases: [(&str, Vec<&str>); 8] = [
            (
                "split",
                vec![
                    "  ok    connector color written: SDR (expected SDR)",
                    none,
                    no_restore,
                    sdr_buffers,
                    found_sdr,
                    vrr,
                    noted,
                ],
            ),
            (
                "delay",
                vec![
                    "  ok    connector color written: SDR (expected SDR)",
                    no_restore,
                    noted,
                ],
            ),
            (
                "hdr-pattern",
                vec![
                    "  ok    connector color written: HDR, SDR (expected HDR, SDR)",
                    none,
                    restored,
                    hdr_buffers,
                    found_sdr,
                    no_miss,
                ],
            ),
            (
                "hdr-toggle",
                [
                    &toggled[..],
                    &[
                        "  ok    HDR switches: to HDR, to SDR, to HDR (expected to HDR, to SDR, to \
                       HDR)",
                        "  note  HDR switch 1: n=1 from=\"sdr\" to=\"hdr\" shows=\"hdr\" \
                         rolled_back=false rollback_failed=false completed_on_resume=false \
                         black_ms=33.1 apply_ms=121.4 set_format_ms=2.2 first_frame=\"flip\" \
                         first_frame_ms=16.7 link_status=\"good\" vrr_enabled=false \
                         total_ms=190.5",
                        "  ok    modesets 1 (seq 1), 1 flipped; expected 1 for 0 resumes",
                    ],
                ]
                .concat(),
            ),
            (
                "hdr-rollback",
                [
                    &toggled[..],
                    &[
                        "  ok    HDR switches: to HDR, to SDR rolled back (expected to HDR, to SDR \
                       rolled back)",
                        "  note  HDR switch 2: n=2 from=\"hdr\" to=\"sdr\" shows=\"hdr\" \
                         rolled_back=true rollback_failed=false completed_on_resume=false \
                         black_ms=33.1 apply_ms=121.4 set_format_ms=2.2 first_frame=\"refused\" \
                         first_frame_ms=16.7 link_status=\"good\" vrr_enabled=false \
                         total_ms=190.5",
                        "  ok    modesets 1 (seq 1), 1 flipped; expected 1 for 0 resumes",
                    ],
                ]
                .concat(),
            ),
            (
                "hdr-roundtrip",
                vec![
                    "  ok    connector color written: HDR, SDR (expected HDR, SDR)",
                    "  ok    connector color at each resume: HDR, HDR, HDR (expected HDR at each)",
                    restored,
                    hdr_buffers,
                    "  ok    round trips: 3 VT switches, 3 pauses, 3 resumes (expected 3 each)",
                    "  ok    census after resume: [], [], []",
                ],
            ),
            (
                "leftover-make",
                vec![
                    "  ok    exit code 137 (expected 137: KILLed on purpose)",
                    "  ok    connector color written: HDR (expected HDR)",
                    no_restore,
                    hdr_buffers,
                ],
            ),
            (
                "leftover-start",
                vec![
                    "  ok    the start found max bpc 10 (expected 10: what leftover-make left)",
                    "  ok    connector color written: SDR (expected SDR)",
                    no_restore,
                    sdr_buffers,
                ],
            ),
        ];
        for (run, expected) in cases {
            let report = Report::of(&s4(run)).unwrap();
            assert!(report.passed(), "{report}");
            let text = report.to_string();
            for line in expected {
                assert!(text.contains(line), "{run}: {line:?} in\n{text}");
            }
            assert_eq!(
                text.contains("at each resume"),
                run == "hdr-roundtrip",
                "only the runs with round trips: {text}"
            );
        }
    }

    /// hdr-toggle and hdr-rollback show no client, cursor or moving effect, and kokewm draws
    /// only what changed: their frames are the start's and, at each switch, a black frame
    /// and the first frame after it, each flipped long after the frame before. hdr-rollback's
    /// refused first frame and retry leave no line, and its rollback's frame flips as any
    /// frame does: the start's is the only modeset (S4).
    #[test]
    fn the_switch_runs_pass_with_the_few_frames_a_still_screen_submits() {
        for (run, count) in [("hdr-toggle", 7), ("hdr-rollback", 5)] {
            let lines = (1..=count).map(|seq| Line {
                vblank: Some(1000 + 1200 * seq),
                work: false,
                modeset: seq == 1,
                ..Line::new(seq)
            });
            let files = RunFiles {
                stats: Some(stats(lines)),
                ..s4(run)
            };
            let report = Report::of(&files).unwrap();
            assert!(report.passed(), "{run}: {report}");
            let submitted = format!("  ok    submitted {count} (at least 1)");
            assert!(report.to_string().contains(&submitted), "{run}: {report}");
        }
    }

    /// Each color condition of an S4 run fails it on its own, with a line that says why.
    #[test]
    fn the_s4_runs_fail_each_broken_color_condition() {
        let cases: Vec<(&str, Story, &str)> = vec![
            (
                "hdr-pattern",
                Story {
                    writes: &["sdr"],
                    ..story("hdr-pattern")
                },
                "connector color written: SDR (expected HDR, SDR)",
            ),
            (
                "hdr-pattern",
                Story {
                    writes: &["colorspace=Bt2020Rgb max_bpc=10"],
                    ..story("hdr-pattern")
                },
                "connector color written: other, SDR (expected HDR, SDR)",
            ),
            (
                "hdr-pattern",
                Story {
                    restore: None,
                    ..story("hdr-pattern")
                },
                "color restore at the exit: none (expected ok)",
            ),
            (
                "hdr-pattern",
                Story {
                    restore: Some(RESTORE_SKIPPED),
                    ..story("hdr-pattern")
                },
                "color restore at the exit: skipped: session paused (expected ok)",
            ),
            (
                "hdr-pattern",
                Story {
                    restore: Some(RESTORE_FAILED),
                    ..story("hdr-pattern")
                },
                "color restore at the exit: failed (expected ok)",
            ),
            (
                "hdr-pattern",
                Story {
                    fourccs: &["XR24"],
                    ..story("hdr-pattern")
                },
                "scanout buffers: XR24 first, XR24 last (expected XR30, XR30)",
            ),
            (
                "hdr-toggle",
                Story {
                    switches: &[Sw::Done("sdr", "hdr"), Sw::Done("hdr", "sdr")],
                    ..story("hdr-toggle")
                },
                "HDR switches: to HDR, to SDR (expected to HDR, to SDR, to HDR)",
            ),
            (
                "hdr-toggle",
                Story {
                    switches: &[
                        Sw::Done("sdr", "hdr"),
                        Sw::Abandoned("hdr", "sdr"),
                        Sw::Done("sdr", "hdr"),
                    ],
                    ..story("hdr-toggle")
                },
                "HDR switches: to HDR, to SDR abandoned, to HDR (expected to HDR, to SDR, to HDR)",
            ),
            (
                "hdr-toggle",
                Story {
                    switches: &[
                        Sw::Done("sdr", "hdr"),
                        Sw::InjectedRollback("hdr", "sdr"),
                        Sw::Done("sdr", "hdr"),
                    ],
                    ..story("hdr-toggle")
                },
                "HDR switches: to HDR, to SDR rolled back, to HDR (expected to HDR, to SDR, to \
                 HDR)",
            ),
            (
                "hdr-toggle",
                Story {
                    fourccs: &["XR24", "XR30", "XR24"],
                    ..story("hdr-toggle")
                },
                "scanout buffers: XR24 first, XR24 last (expected XR24, XR30)",
            ),
            (
                "hdr-rollback",
                Story {
                    switches: &[Sw::Done("sdr", "hdr"), Sw::Done("hdr", "sdr")],
                    ..story("hdr-rollback")
                },
                "HDR switches: to HDR, to SDR (expected to HDR, to SDR rolled back)",
            ),
            (
                "hdr-pattern",
                Story {
                    writes: &["colorspace=Bt2020Rgb hdr_metadata=\"eotf=SDR max_cll=1107 \
                         max_fall=972\" max_bpc=10"],
                    ..story("hdr-pattern")
                },
                "connector color written: other, SDR (expected HDR, SDR)",
            ),
            (
                "hdr-roundtrip",
                Story {
                    at_resumes: &["sdr", "hdr", "hdr"],
                    ..story("hdr-roundtrip")
                },
                "connector color written: HDR, SDR, HDR, SDR (expected HDR, SDR)",
            ),
            (
                "hdr-roundtrip",
                Story {
                    at_resumes: &["sdr", "hdr", "hdr"],
                    ..story("hdr-roundtrip")
                },
                "connector color at each resume: SDR, HDR, HDR (expected HDR at each)",
            ),
            // Activations that write nothing: the writes' sequence is HDR, SDR all the same.
            (
                "hdr-roundtrip",
                Story {
                    at_resumes: &[],
                    ..story("hdr-roundtrip")
                },
                "connector color at each resume: nothing, nothing, nothing (expected HDR at each)",
            ),
            (
                "hdr-roundtrip",
                Story {
                    at_resumes: &["hdr", "hdr"],
                    ..story("hdr-roundtrip")
                },
                "connector color at each resume: HDR, HDR, nothing (expected HDR at each)",
            ),
            (
                "leftover-make",
                Story {
                    restore: Some(RESTORED),
                    ..story("leftover-make")
                },
                "color restore at the exit: ok (expected none)",
            ),
            (
                "leftover-start",
                Story {
                    found_max_bpc: 8,
                    ..story("leftover-start")
                },
                "the start found max bpc 8 (expected 10: what leftover-make left)",
            ),
            (
                "split",
                Story {
                    writes: &["hdr"],
                    ..story("split")
                },
                "connector color written: HDR (expected SDR)",
            ),
        ];
        for (run, story, expected) in cases {
            let report = Report::of(&s4_with(run, &story)).unwrap();
            assert!(
                failures(&report).iter().any(|l| l.contains(expected)),
                "{run}: {expected:?} in {:#?}\n{report}",
                failures(&report)
            );
        }
        let other = wrote("colorspace=Bt2020Rgb max_bpc=10");
        let report = Report::of(&s4_with(
            "hdr-pattern",
            &Story {
                writes: &["colorspace=Bt2020Rgb max_bpc=10"],
                ..story("hdr-pattern")
            },
        ))
        .unwrap();
        assert!(
            report.to_string().contains(&format!("        {other}\n")),
            "the line of a state that is neither: {report}"
        );
    }

    /// A run KILLed on purpose (leftover-make) ends with 137 and no exit summary; one that
    /// exited by itself did not leave the HDR it was to leave.
    #[test]
    fn leftover_make_must_be_killed() {
        let mut exited = s4("leftover-make");
        exited.exit_code = Some("0".to_owned());
        let report = Report::of(&exited).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("exit code 0 (expected 137: KILLed on purpose)")),
            "{report}"
        );
        let mut smoke = clean("smoke");
        smoke.exit_code = Some("137".to_owned());
        let report = Report::of(&smoke).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("exit code 137")),
            "{report}"
        );
    }

    /// hdr-pattern judges the renderer without Vulkan validation (G-R4): no due flip may miss
    /// its vblank. The runs with validation (`--validation fatal`: split, and M1a's
    /// validation) note their misses, as delay does: G-R4 judges the misses only without
    /// validation (the user's decision of 2026-10-03).
    #[test]
    fn hdr_pattern_misses_no_vblank_and_the_validation_runs_note_their_misses() {
        let missed_once = |files: RunFiles| {
            let lines = frames(700)
                .into_iter()
                .map(|l| Line {
                    vblank: Some(1000 + l.seq + u64::from(l.seq >= 30)),
                    ..l
                })
                .collect::<Vec<_>>();
            RunFiles {
                stats: Some(stats(lines)),
                ..files
            }
        };
        let report = Report::of(&missed_once(s4("hdr-pattern"))).unwrap();
        assert!(
            failures(&report)
                .iter()
                .any(|l| l.contains("missed vblanks 1 of 699 due flips (0.14 %; target 0)")),
            "{report}"
        );
        for files in [
            s4("split"),
            s4("delay"),
            clean_with("validation", 700, "0x10000000000000c"),
        ] {
            let report = Report::of(&missed_once(files)).unwrap();
            assert!(report.passed(), "{report}");
            assert!(
                report
                    .to_string()
                    .contains("  note  missed vblanks 1 of 699 due flips (0.14 %"),
                "{report}"
            );
        }
    }

    /// A switch's retry of a refused first frame (T3: `reset_state`, then the frame again)
    /// adds no modeset, whichever frame it retried and whether it flipped or was refused:
    /// within the session Smithay's `reset_state` reads back from the kernel the CRTC that
    /// kokewm committed, so no commit is pending and the retry goes out as a page flip (S4's
    /// hdr-rollback, whose stats have the start's modeset only).
    #[test]
    fn a_retried_first_frame_adds_no_modeset() {
        let with = |run: &str, switches: &'static [Sw], modeset_at_200: bool| {
            let mut files = s4_with(
                run,
                &Story {
                    switches,
                    ..story(run)
                },
            );
            let lines = frames(700)
                .into_iter()
                .map(|l| Line {
                    modeset: l.seq == 1 || (modeset_at_200 && l.seq == 200),
                    ..l
                })
                .collect::<Vec<_>>();
            files.stats = Some(stats(lines));
            files
        };
        let cases: [(&str, &str, &'static [Sw]); 3] = [
            (
                "the goal's frame refused once, and its retry flipped",
                "hdr-toggle",
                &[
                    Sw::Done("sdr", "hdr"),
                    Sw::Retried("hdr", "sdr"),
                    Sw::Done("sdr", "hdr"),
                ],
            ),
            (
                "S4's: the goal's retry refused, and the rollback's frame flipped",
                "hdr-rollback",
                story("hdr-rollback").switches,
            ),
            (
                "the rollback's frame refused once too, and its retry flipped",
                "hdr-rollback",
                &[
                    Sw::Done("sdr", "hdr"),
                    Sw::InjectedRollbackRetried("hdr", "sdr"),
                ],
            ),
        ];
        for (why, run, switches) in cases {
            let report = Report::of(&with(run, switches, false)).unwrap();
            assert!(report.passed(), "{why}: {report}");
            assert!(
                report
                    .to_string()
                    .contains("  ok    modesets 1 (seq 1), 1 flipped; expected 1 for 0 resumes\n"),
                "{why}: {report}"
            );
            let report = Report::of(&with(run, switches, true)).unwrap();
            assert!(
                failures(&report)
                    .iter()
                    .any(|l| l
                        .contains("modesets 2 (seq 1, 200), 2 flipped; expected 1 for 0 resumes")),
                "{why}: {report}"
            );
        }
    }

    /// hdr-rollback's rollback is of the first frame it refuses on purpose: a rollback of
    /// another step, or one KMS caused (Smithay's WARN before it), fails the run although
    /// the switches end as expected.
    #[test]
    fn hdr_rollback_fails_a_rollback_it_did_not_inject() {
        let injected = s4("hdr-rollback");
        let log = injected.kokewm_log.clone().unwrap();
        let warn = format!(
            "{}: {} step=\"first_frame\"",
            color::HDR,
            color::STEP_FAILED
        );
        assert!(log.contains(&warn), "{log}");
        let refused_state = "  WARN smithay::backend::drm::surface::atomic: New screen \
                             configuration invalid!:\n\tAtomicRequest { .. }\n\tInvalid argument \
                             (os error 22)\n";
        for (why, log, unexpected) in [
            (
                "a refused Apply",
                log.replace(&warn, &warn.replace("first_frame", "apply")),
                "a step of the color switch failed; rolling back step=\"apply\"",
            ),
            (
                "KMS refused the retry",
                log.replace(
                    &format!("  WARN {warn}"),
                    &format!("{refused_state}2026-10-01T01:15:12.202000Z  WARN {warn}"),
                ),
                "New screen configuration invalid!:",
            ),
        ] {
            let report = Report::of(&RunFiles {
                kokewm_log: Some(log),
                ..s4("hdr-rollback")
            })
            .unwrap();
            assert!(
                failures(&report)
                    .iter()
                    .any(|l| l.contains("WARN and ERROR outside the allowlist: 1")),
                "{why}: {report}"
            );
            let text = report.to_string();
            assert!(text.contains(unexpected), "{why}: {report}");
            assert!(
                text.contains("  ok    HDR switches: to HDR, to SDR rolled back"),
                "{why}: {report}"
            );
        }
    }

    /// This machine's heads as S5a and S5 drive them (m2-plan 1.3, 7.2): each connector, its
    /// id, its CRTC and its mode (DP-2 at `dp2_mhz`).
    pub(super) fn desk_heads(dp2_mhz: u32) -> [(&'static str, u32, u32, i32, i32, u32); 3] {
        [
            ("HDMI-A-2", 548, 80, 1920, 1080, 60_000),
            ("DP-2", 521, 151, 3840, 2160, dp2_mhz),
            ("DP-4", 535, 222, 1920, 1080, 60_000),
        ]
    }

    /// kokewm's log of an M2 session run that drove `heads` one by one at its start, with
    /// `middle` after them, ended by the exit binding.
    pub(super) fn m2_log(heads: &[(&str, u32, u32, i32, i32, u32)], middle: &[String]) -> String {
        let mut lines = vec![
            format!("2026-10-05T01:15:00.000001Z  INFO kokewm: kokewm starting build={BUILD}"),
            "2026-10-05T01:15:00.100000Z  WARN smithay::backend::drm::device::fd: Unable to \
             become drm master, assuming unprivileged mode"
                .to_owned(),
        ];
        for &(name, id, crtc, w, h, mhz) in heads {
            lines.extend([
                format!(
                    "2026-10-05T01:15:00.200000Z  INFO kokewm_core::app::tty: scanout chain \
                     connector={id} fourcc=XR24 modifiers=[\"0x10000000000000c\"]"
                ),
                format!(
                    "2026-10-05T01:15:00.200100Z  INFO kokewm_core::app::tty: fencing \
                     connector={id} crtc={crtc} supported=true"
                ),
                "2026-10-05T01:15:00.250000Z  INFO kokewm_core::output::drm::kms: scanout \
                 buffer fourcc=XR24 modifier=0x10000000000000c \
                 modifier_name=I915_FORMAT_MOD_4_TILED_DG2_RC_CCS_CC candidates=[]"
                    .to_owned(),
                format!(
                    "2026-10-05T01:15:00.300000Z  INFO kokewm_core::app::tty::heads: the head \
                     shows an output connector={name} output=1 x=0 y=0 scale=1"
                ),
                format!(
                    "2026-10-05T01:15:00.300100Z  INFO kokewm_core::app::tty::outputs: head \
                     driven connector=\"{name}\" crtc={crtc} width={w} height={h} \
                     refresh_mhz={mhz} modifiers=Explicit"
                ),
            ]);
        }
        lines.extend(middle.iter().cloned());
        lines.extend([
            "2026-10-05T01:20:00.000000Z  INFO kokewm_core::app::actions: exiting on a binding"
                .to_owned(),
            format!("2026-10-05T01:20:00.500000Z  INFO kokewm_core::app::stop: {EXIT}"),
        ]);
        lines.join("\n") + "\n"
    }

    /// The log lines of `n` VT round trips by the VT binding (Ctrl+Alt+F2 there, and back).
    fn round_trips_by_binding(n: u32) -> Vec<String> {
        (1..=n)
            .flat_map(|n| {
                [
                    format!(
                        "2026-10-05T01:1{n}:20.000000Z  INFO kokewm_core::app::actions: \
                         switching the VT vt=2"
                    ),
                    format!(
                        "2026-10-05T01:1{n}:20.002000Z  INFO kokewm_core::app::tty: session \
                         paused n={n}"
                    ),
                    format!(
                        "2026-10-05T01:1{n}:25.000000Z  INFO kokewm_core::app::tty: session \
                         activated n={n}"
                    ),
                    format!(
                        "2026-10-05T01:1{n}:27.100000Z  INFO kokewm_core::app::tty: census \
                         after resume n={n} changes=[] color_changed=false"
                    ),
                ]
            })
            .collect()
    }

    /// The stats of the heads named `outputs`, written to one file as kokewm's heads do: 10
    /// frames of each per active period, the first of each a modeset, `resumes` resumes.
    pub(super) fn m2_stats(outputs: &[&str], resumes: u64) -> String {
        let mut text = String::new();
        for seq in 1..=10 * (resumes + 1) {
            for output in outputs {
                let period = (seq - 1) / 10;
                let line = Line {
                    vblank: Some(1000 + seq + 5000 * period),
                    modeset: seq % 10 == 1,
                    ..Line::new(seq)
                };
                text += &format!("output={output} {}", line.text());
            }
        }
        text
    }

    /// The files of a clean M2 run `run` on this machine's heads, DP-2 at `dp2_mhz`, with
    /// `trips` VT round trips by the binding.
    pub(super) fn m2(run: &str, dp2_mhz: u32, trips: u32) -> RunFiles {
        let heads = desk_heads(dp2_mhz);
        RunFiles {
            kokewm_log: Some(m2_log(&heads, &round_trips_by_binding(trips))),
            stats: Some(m2_stats(&heads.map(|(name, ..)| name), u64::from(trips))),
            ..clean(run)
        }
    }

    /// S5a's runs (m2-plan 7.2): kokewm drives the three heads in the modes of the run's
    /// `outputs.toml`, each flips on its own CRTC (its stats lines name its output), the user
    /// makes a VT round trip with the binding and ends the run with the exit binding.
    #[test]
    fn an_s5a_run_passes_with_each_head_in_its_mode_flipping_on_its_own() {
        for (run, dp2_mhz) in [("s5a-60hz", 60_000), ("s5a-144hz", 143_998)] {
            let report = Report::of(&m2(run, dp2_mhz, 1)).unwrap();
            assert!(report.passed(), "{report}");
            let text = report.to_string();
            let dp2 = if dp2_mhz == 60_000 {
                "60.000"
            } else {
                "143.998"
            };
            for expected in [
                format!(
                    "  ok    heads driven: HDMI-A-2 1920x1080@60.000, DP-2 3840x2160@{dp2}, \
                     DP-4 1920x1080@60.000\n"
                ),
                "  ok    heads refused: none\n".to_owned(),
                "  ok    fencing supported=true on each of 3 chains\n".to_owned(),
                "  ok    ended by the exit binding (Mod+Shift+E twice)\n".to_owned(),
                "  ok    round trips: 1 VT switches, 1 pauses, 1 resumes (at least 1)\n".to_owned(),
                "  ok    census after resume: []\n".to_owned(),
            ] {
                assert!(text.contains(&expected), "{expected:?} in\n{text}");
            }
            for output in ["HDMI-A-2", "DP-2", "DP-4"] {
                for expected in [
                    format!("  ok    {output}: submitted 20 (at least 1)\n"),
                    format!(
                        "  ok    {output}: modesets 2 (seq 1, 11), 2 flipped; expected 2 for 1 \
                         resumes\n"
                    ),
                    format!("  ok    {output}: vblank_seq not increasing: 0\n"),
                    format!("  note  {output}: missed vblanks 0 of 18 due flips"),
                ] {
                    assert!(text.contains(&expected), "{expected:?} in\n{text}");
                }
            }
        }
    }

    /// A head that shows nothing new may commit only frames the GPU has completed: the heads
    /// together need a pending IN_FENCE, not each of them.
    #[test]
    fn the_heads_together_need_a_pending_in_fence() {
        let signaled = |stats: &str, output: &str| {
            stats
                .lines()
                .map(|l| {
                    if output.is_empty() || l.starts_with(&format!("output={output} ")) {
                        l.replace("in_fence=pending", "in_fence=signaled")
                    } else {
                        l.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n"
        };
        let run = m2("s5a-60hz", 60_000, 1);
        let stats = run.stats.clone().unwrap();
        let idle = Report::of(&RunFiles {
            stats: Some(signaled(&stats, "DP-4")),
            ..run.clone()
        })
        .unwrap();
        assert!(idle.passed(), "{idle}");
        assert!(
            idle.to_string()
                .contains("  ok    in_fence pending on the heads together: 40 (at least 1)\n"),
            "{idle}"
        );
        let none = Report::of(&RunFiles {
            stats: Some(signaled(&stats, "")),
            ..run
        })
        .unwrap();
        assert!(
            failures(&none)
                .iter()
                .any(|l| l.contains("in_fence pending on the heads together: 0")),
            "{none}"
        );
    }

    /// Each condition of an S5a run fails it on its own: a head not driven, or driven in
    /// another mode, a head KMS refused, a head without frames, an end other than the exit
    /// binding, no round trip.
    #[test]
    fn an_s5a_run_fails_each_broken_head_condition() {
        let heads = desk_heads(143_998);
        let names = heads.map(|(name, ..)| name);
        let trips = round_trips_by_binding(1);
        let refused = "2026-10-05T01:15:00.400000Z  WARN kokewm_core::app::tty::outputs: KMS \
                       refused a head; driving the heads as they were connector=\"DP-4\" \
                       error=the first frame failed: KMS rejected the frame";
        let mut by_signal = m2("s5a-144hz", 143_998, 1);
        by_signal.kokewm_log = by_signal.kokewm_log.map(|log| {
            log.replace(
                "INFO kokewm_core::app::actions: exiting on a binding",
                "INFO kokewm_core::app::stop: exiting on a signal signal=SIGTERM",
            )
        });
        let mut by_time = m2("s5a-144hz", 143_998, 1);
        by_time.kokewm_log = by_time.kokewm_log.map(|log| {
            log.replace(
                "INFO kokewm_core::app::actions: exiting on a binding",
                "INFO kokewm_core::app::stop: exiting after the requested time",
            )
        });
        let cases: Vec<(&str, RunFiles, &str)> = vec![
            (
                "DP-4 not driven",
                RunFiles {
                    kokewm_log: Some(m2_log(&heads[..2], &trips)),
                    ..m2("s5a-144hz", 143_998, 1)
                },
                "heads driven: HDMI-A-2 1920x1080@60.000, DP-2 3840x2160@143.998 (expected \
                 HDMI-A-2 1920x1080@60, DP-2 3840x2160@144, DP-4 1920x1080@60)",
            ),
            (
                "DP-2 at 60 Hz",
                RunFiles {
                    kokewm_log: Some(m2_log(&desk_heads(60_000), &trips)),
                    ..m2("s5a-144hz", 143_998, 1)
                },
                "heads driven: HDMI-A-2 1920x1080@60.000, DP-2 3840x2160@60.000, DP-4",
            ),
            (
                "a head refused",
                RunFiles {
                    kokewm_log: Some(m2_log(
                        &heads,
                        &[vec![refused.to_owned()], trips.clone()].concat(),
                    )),
                    ..m2("s5a-144hz", 143_998, 1)
                },
                "heads refused: 1",
            ),
            (
                "no frames of DP-4",
                RunFiles {
                    stats: Some(m2_stats(&names[..2], 1)),
                    ..m2("s5a-144hz", 143_998, 1)
                },
                "frames of each head: DP-2, HDMI-A-2 (expected DP-2, DP-4, HDMI-A-2)",
            ),
            (
                "ended by a signal",
                by_signal,
                "ended by the exit binding (Mod+Shift+E twice)",
            ),
            (
                "ended by its time",
                by_time,
                "ended by the exit binding (Mod+Shift+E twice)",
            ),
            (
                "no round trip",
                m2("s5a-144hz", 143_998, 0),
                "round trips: 0 VT switches, 0 pauses, 0 resumes (at least 1)",
            ),
        ];
        for (why, files, failure) in cases {
            let report = Report::of(&files).unwrap();
            assert!(
                failures(&report).iter().any(|l| l.contains(failure)),
                "{why}: {failure:?} in\n{report}"
            );
        }
    }

    /// The designed retry of a refused head with implicit modifiers (m2-plan 3.22), with
    /// Smithay's WARNs of the refusal before it, is allowed when kokewm then drives the
    /// head, and noted; a retry KMS refused too is not.
    #[test]
    fn a_heads_retry_with_implicit_modifiers_is_allowed_when_the_head_is_then_driven() {
        let heads = desk_heads(143_998);
        let refused_frame = "2026-10-05T01:15:00.260000Z  WARN drm_atomic{crtc=151}: \
                             smithay::backend::drm::surface::atomic: New screen \
                             configuration invalid!:\n\tAtomicRequest { .. }\n\tInvalid \
                             argument (os error 22)\n";
        let refused_buffers = "2026-10-05T01:15:00.260000Z  WARN \
                               smithay::backend::drm::compositor: Mode-setting failed with \
                               buffer format Format { code: XR24, modifier: \
                               I915_4_TILED_DG2_RC_CCS_CC }: DRM access error\n\
                               2026-10-05T01:15:00.260100Z  WARN \
                               smithay::backend::drm::compositor: Preferred format XR24 not \
                               available: TestFailed\n";
        let retry = "2026-10-05T01:15:00.270000Z  WARN kokewm_core::app::tty::outputs: KMS \
                     refused the head; asking again with implicit modifiers \
                     connector=\"DP-2\" error=the first frame failed: KMS rejected the frame\n";
        let implicit = |log: String| {
            log.replace(
                "head driven connector=\"DP-2\" crtc=151 width=3840 height=2160 \
                 refresh_mhz=143998 modifiers=Explicit",
                "head driven connector=\"DP-2\" crtc=151 width=3840 height=2160 \
                 refresh_mhz=143998 modifiers=Implicit",
            )
        };
        let base = m2_log(&heads, &round_trips_by_binding(1));
        let dp2_chain = "INFO kokewm_core::app::tty: scanout chain connector=521";
        let at = base.find(dp2_chain).unwrap();
        let line_start = base[..at].rfind('\n').unwrap() + 1;
        for (why, inserted) in [
            ("the first frame refused", format!("{refused_frame}{retry}")),
            ("the chain refused", format!("{refused_buffers}{retry}")),
        ] {
            let log = implicit(format!(
                "{}{inserted}{}",
                &base[..line_start],
                &base[line_start..]
            ));
            let report = Report::of(&RunFiles {
                kokewm_log: Some(log.clone()),
                ..m2("s5a-144hz", 143_998, 1)
            })
            .unwrap();
            assert!(report.passed(), "{why}: {report}");
            let text = report.to_string();
            assert!(
                text.contains("  note  implicit retries: DP-2\n")
                    && text.contains(
                        "  note  allowed: 1x WARN kokewm_core::app::tty::outputs: \
                                      KMS refused the head; asking again with implicit \
                                      modifiers"
                    ),
                "{why}: {text}"
            );

            let tiled = log.replacen(
                "scanout buffer fourcc=XR24 modifier=0x10000000000000c",
                "scanout buffer fourcc=XR24 modifier=0x100000000000001",
                1,
            );
            let report = Report::of(&RunFiles {
                kokewm_log: Some(tiled.clone()),
                ..m2("s5a-144hz", 143_998, 1)
            })
            .unwrap();
            assert!(
                report.passed()
                    && report
                        .to_string()
                        .contains("; 1 heads with the implicit modifier, 1 outside the stage"),
                "{why}: the driver's choice for the implicit modifier: {report}"
            );
            let explicit = tiled.replace("modifiers=Implicit", "modifiers=Explicit");
            let report = Report::of(&RunFiles {
                kokewm_log: Some(explicit),
                ..m2("s5a-144hz", 143_998, 1)
            })
            .unwrap();
            assert!(
                failures(&report)
                    .iter()
                    .any(|l| l.contains("scanout buffer XR24 (unknown) (0x100000000000001)")),
                "{why}: {report}"
            );

            let refused_again = log.replace(
                "INFO kokewm_core::app::tty::outputs: head driven connector=\"DP-2\"",
                "WARN kokewm_core::app::tty::outputs: KMS refused a head; driving the heads \
                 as they were connector=\"DP-2\" error=x\n2026-10-05T01:15:00.300100Z  INFO \
                 kokewm_core::app::tty::outputs: head driven connector=\"DP-2\"",
            );
            let report = Report::of(&RunFiles {
                kokewm_log: Some(refused_again),
                ..m2("s5a-144hz", 143_998, 1)
            })
            .unwrap();
            let failures = failures(&report);
            assert!(
                failures
                    .iter()
                    .any(|l| l.contains("WARN and ERROR outside the allowlist: 2")),
                "{why}: the retry and the rollback: {report}"
            );
        }
    }

    /// S5a's check (m2-plan 7.2): `--tty-check` names the three monitors, each with the
    /// `[[output]]` of the session's `outputs.toml` that applies to it.
    #[test]
    fn the_s5a_check_names_each_monitor_with_its_profile() {
        let identity = |connector: &str, profile: &str| {
            format!(
                "2026-10-05T01:15:00.150000Z  INFO kokewm_core::app::tty::start: output \
                 identity connector={connector} make=\"IOC\" model=\"27M2V\" \
                 serial=\"MASKED\" profile={profile}"
            )
        };
        let check = |identities: &[String]| RunFiles {
            kokewm_log: Some(log("0x10000000000000c", identities, None)),
            stats: None,
            ..clean("s5a-check")
        };
        let three = [
            identity("HDMI-A-2", "1"),
            identity("DP-2", "2"),
            identity("DP-4", "3"),
        ];
        let report = Report::of(&check(&three)).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report.to_string().contains(
                "  ok    monitors: HDMI-A-2 IOC 27M2V [[output]] 1, DP-2 IOC 27M2V [[output]] \
                 2, DP-4 IOC 27M2V [[output]] 3\n"
            ),
            "{report}"
        );
        for (why, identities) in [
            (
                "no profile",
                vec![three[0].clone(), identity("DP-2", "none"), three[2].clone()],
            ),
            ("a monitor missing", three[..2].to_vec()),
        ] {
            let report = Report::of(&check(&identities)).unwrap();
            assert!(
                failures(&report).iter().any(|l| l.contains("monitors: ")),
                "{why}: {report}"
            );
        }
    }

    /// S5's runs (m2-plan 7.3): s5-desk needs three round trips, s5-x and s5-game none; all
    /// drive DP-2 at 144 Hz and end by the exit binding.
    #[test]
    fn the_s5_runs_drive_dp2_at_144_hz() {
        let report = Report::of(&m2("s5-desk", 143_998, 3)).unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report
                .to_string()
                .contains("  ok    round trips: 3 VT switches, 3 pauses, 3 resumes (at least 3)\n"),
            "{report}"
        );
        let report = Report::of(&m2("s5-desk", 143_998, 2)).unwrap();
        assert!(!report.passed(), "{report}");
        for run in ["s5-x", "s5-game"] {
            let report = Report::of(&m2(run, 143_998, 0)).unwrap();
            assert!(report.passed(), "{run}: {report}");
            let report = Report::of(&m2(run, 60_000, 0)).unwrap();
            assert!(
                failures(&report).iter().any(|l| l.contains("heads driven")),
                "{run}: {report}"
            );
        }
    }
}
