// SPDX-License-Identifier: GPL-3.0-or-later
//! What S9a's and S9's runs check beyond a session's (m5a-plan 7.0–7.5;
//! docs/design/m5a-s9.md 3). The first line of an S9 report is what the run ran (7.0): the
//! build with its commit, kokewm's and kokectl's sha256, the configuration's, the staged
//! host's build and Smithay's pinned rev with kokeWM's patch of it (`artifacts.txt`); S9a's
//! probe run names the probe it ran instead. Then each row's evidence: each head's planes as
//! its frames took them (the stats' plane columns: `primary=`, `overlays=`, `cursor=`,
//! `vrr=`), the sections the run's helper marked (`marks.log`), VRR's steps in kokewm's
//! log, the flip intervals under VRR, the scheduler's A/B with its latency distribution, and
//! kokeWM's census at the start and the end. What the user saw is the user's verdict; the
//! rows of several runs come together in [`session_summary`] (7.6: one build's rows only).

use std::collections::BTreeMap;

use super::census;
use super::clock::RunClock;
use super::kokectl_log::{self, KokectlCommand};
use super::kokewm_log::{LogEvent, utc_micros};
use super::run_dir::RunFiles;
use super::sched_ab::{self, HeadAb, Setting, ms, rank};
use super::{KOKEWM_CORE, Report, listed};
use crate::stats_log::{self, TtyFrameLine};

/// The rows of m5a-plan 7.2–7.5 a run is, by what the report checks of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum S9Row {
    /// s9-check: every head's cursor on its plane, and VRR as `kokectl output status` says.
    Check,
    /// s9-cursor, s9-cursor-48: the cursor on its plane in most frames that want one.
    Cursor,
    /// s9-scanout: DP-2 and DP-4 scanned out, an overlay taken at least once.
    Scanout,
    /// s9-holds: the scanout's holds back as they were (the census).
    Holds,
    /// s9-feedback: the client got the scanout tranche, and a head scanned out.
    Feedback,
    /// s9-capture: no scanout of DP-2 while it is captured, back after; the embedded cursor
    /// composited.
    Capture,
    /// s9-effects: DP-2 scanned out, stopped for the effects, and scanned out again.
    Effects,
    /// s9-hygiene: the census taken, and the desktop's fingerprint as at the session's start.
    Hygiene,
    /// s9-vrr: VRR applied on DP-2, none refused, the 60 fps video's intervals at its rate,
    /// and VRR off again about 500 ms after the video.
    Vrr,
    /// s9-vrr-toggle: none refused, VRR off while locked.
    VrrToggle,
    /// s9-vrr-cursor: a still screen with a moving cursor flips at most at VRR's lowest rate.
    VrrCursor,
    /// s9-sched: the scheduler's A/B (m5a-plan 2.1 の 8).
    Sched,
    /// s9-hdr: no scanout and the cursor composited while DP-2 shows HDR, both back after.
    Hdr,
    /// s9-edges: no scanout while locked or powered off, VRR, the plane and the scanout back
    /// after, VRR wanted on DP-2 alone, the census as it was.
    Edges,
    /// s9-config: each configuration's TEST before any modeset.
    Config,
    /// s9-lost: each head's first frame after a rebuild composited, then the planes and VRR
    /// back (the losses themselves are the session's checks, `ExpectedLosses::ByHand`).
    Lost,
    /// s9-use: what the planes did, and the census, for the reader.
    Use,
}

/// The heads of this machine (m5a-plan 1.3).
const DP2: &str = "DP-2";
const DP4: &str = "DP-4";
const HDMI: &str = "HDMI-A-2";
/// The lowest refresh of DP-2's VRR range (its EDID, V1: 48–160 Hz).
const DP2_VRR_MIN_HZ: u64 = 48;
/// A still section's wait between flips may pass the period of DP-2's lowest rate by this
/// much (as much again: the deferred cursor flip lands a refresh after its timer, and the
/// user's hand is not a clock).
const STILL_WAIT_ALLOWANCE_NS: i128 = 1_000_000_000 / DP2_VRR_MIN_HZ as i128;
/// The 60 fps video's frame interval, ns, and how far an interval may be from it (2.1 の 6).
const VIDEO_INTERVAL_NS: u64 = 16_666_667;
const VIDEO_TOLERANCE_NS: u64 = 1_000_000;
/// The share of the video's intervals that must be near its rate.
const VIDEO_SHARE: f64 = 0.95;
/// VRR goes off this long after the fullscreen client left, give or take (4.6's debounce).
const VRR_EXIT_NS: i128 = 500_000_000;
const VRR_EXIT_TOLERANCE_NS: i128 = 100_000_000;
/// While locked, VRR may still be on for this long (the lock's frame and its flip).
const VRR_LOCK_SETTLE_NS: i128 = 600_000_000;
/// grim's shots each capture of s9-capture needs (tty-run.sh's `CAPTURE_SECS`).
const CAPTURE_SHOTS: usize = 20;
/// The census kinds the scanout holds and their buffers count in (m5a-s9 3.2 (d)).
pub(super) const HOLD_KINDS: [&str; 4] = ["app.scanout_holds", "gpu.", "kms.", "tty."];

/// The plane columns of a stats line (m5a-s9 3.3; J-1770).
pub(super) const PLANE_KEYS: [&str; 4] = ["primary", "overlays", "cursor", "vrr"];

/// A frame's planes as its stats line tells them (m5a-s9 3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlaneFrame {
    head: String,
    t_render: u64,
    /// When its flip came, if it did.
    shown: Option<u64>,
    primary: Option<Primary>,
    /// Overlays taken and wanted.
    overlays: Option<(u32, u32)>,
    cursor: Option<CursorPlane>,
    vrr: Option<Vrr>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Primary {
    Composited,
    Scanout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CursorPlane {
    Plane,
    /// Composited for this reason.
    Composited(String),
    /// The plane was wanted and not taken at this point.
    NotTaken(String),
    /// No cursor shown.
    Hidden,
}

/// VRR at a frame (`vrr=desired/prepared/queued/applied`, each `on` or `off`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Vrr {
    desired: bool,
    applied: bool,
}

impl PlaneFrame {
    /// The head it is a frame of.
    pub(super) fn head(&self) -> &str {
        &self.head
    }

    /// When its render started (CLOCK_MONOTONIC, ns).
    pub(super) fn t_render(&self) -> u64 {
        self.t_render
    }

    /// Where its cursor showed, as the stats' `cursor=` says it (`plane`, `composited:Why`,
    /// `not-taken:At`, `hidden`), if it says.
    pub(super) fn cursor_kind(&self) -> Option<String> {
        self.cursor.as_ref().map(|c| match c {
            CursorPlane::Plane => "plane".to_owned(),
            CursorPlane::Composited(why) => format!("composited:{why}"),
            CursorPlane::NotTaken(at) => format!("not-taken:{at}"),
            CursorPlane::Hidden => "hidden".to_owned(),
        })
    }

    pub(super) fn has_columns(&self) -> bool {
        self.primary.is_some() || self.cursor.is_some() || self.vrr.is_some()
    }

    fn scanout(&self) -> bool {
        self.primary == Some(Primary::Scanout)
    }

    fn applied(&self) -> bool {
        self.vrr.is_some_and(|v| v.applied)
    }
}

/// The plane columns of a stats file's lines, in the file's order; an error names the first
/// malformed value.
pub(super) fn plane_frames(stats: &str) -> Result<Vec<PlaneFrame>, String> {
    let mut frames = Vec::new();
    for (n, line) in stats.lines().enumerate() {
        let fields: BTreeMap<&str, &str> = line
            .split_whitespace()
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let bad = |key: &str| format!("line {}: bad {key}: {line}", n + 1);
        let number = |key: &str| -> Result<Option<u64>, String> {
            fields
                .get(key)
                .map(|v| v.parse().map_err(|_| bad(key)))
                .transpose()
        };
        let [primary_key, overlays_key, cursor_key, vrr_key] = PLANE_KEYS;
        let primary = match fields.get(primary_key) {
            None => None,
            Some(&"composited") => Some(Primary::Composited),
            Some(&"scanout") => Some(Primary::Scanout),
            Some(_) => return Err(bad(primary_key)),
        };
        let overlays = match fields.get(overlays_key) {
            None => None,
            Some(v) => {
                let (taken, wanted) = v.split_once('/').ok_or_else(|| bad(overlays_key))?;
                let taken = taken.parse().map_err(|_| bad(overlays_key))?;
                let wanted = wanted.parse().map_err(|_| bad(overlays_key))?;
                Some((taken, wanted))
            }
        };
        let cursor = match fields.get(cursor_key) {
            None => None,
            Some(&"plane") => Some(CursorPlane::Plane),
            Some(&"hidden") => Some(CursorPlane::Hidden),
            Some(v) => match v.split_once(':') {
                Some(("composited", why)) if !why.is_empty() => {
                    Some(CursorPlane::Composited(why.to_owned()))
                }
                Some(("not-taken", at)) if !at.is_empty() => {
                    Some(CursorPlane::NotTaken(at.to_owned()))
                }
                _ => return Err(bad(cursor_key)),
            },
        };
        let vrr = match fields.get(vrr_key) {
            None => None,
            Some(v) => {
                let states: Vec<&str> = v.split('/').collect();
                let on = |s: &str| match s {
                    "on" => Ok(true),
                    "off" => Ok(false),
                    _ => Err(bad(vrr_key)),
                };
                let [desired, _, _, applied] = states[..] else {
                    return Err(bad(vrr_key));
                };
                for &state in &states {
                    on(state)?;
                }
                Some(Vrr {
                    desired: on(desired)?,
                    applied: on(applied)?,
                })
            }
        };
        frames.push(PlaneFrame {
            head: fields.get("output").unwrap_or(&"the head").to_string(),
            t_render: number("t_render")?.ok_or_else(|| bad("t_render"))?,
            shown: number("t_frame_done")?,
            primary,
            overlays,
            cursor,
            vrr,
        });
    }
    Ok(frames)
}

/// A head's planes over a run (or a part of it): the plane result summary's row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct HeadPlanes {
    frames: usize,
    without_columns: usize,
    composited: usize,
    pub(super) scanout: usize,
    /// Frames that took an overlay, overlays taken, overlays wanted.
    pub(super) overlay_frames: usize,
    overlays_taken: u64,
    pub(super) overlays_wanted: u64,
    pub(super) cursor_plane: usize,
    cursor_composited: BTreeMap<String, usize>,
    cursor_not_taken: BTreeMap<String, usize>,
    cursor_hidden: usize,
    vrr_desired: usize,
    vrr_applied: usize,
}

impl HeadPlanes {
    pub(super) fn of<'a>(frames: impl IntoIterator<Item = &'a PlaneFrame>) -> Self {
        let mut row = Self::default();
        for f in frames {
            row.frames += 1;
            if !f.has_columns() {
                row.without_columns += 1;
            }
            match f.primary {
                Some(Primary::Composited) => row.composited += 1,
                Some(Primary::Scanout) => row.scanout += 1,
                None => {}
            }
            if let Some((taken, wanted)) = f.overlays {
                row.overlay_frames += usize::from(taken > 0);
                row.overlays_taken += u64::from(taken);
                row.overlays_wanted += u64::from(wanted);
            }
            match &f.cursor {
                Some(CursorPlane::Plane) => row.cursor_plane += 1,
                Some(CursorPlane::Composited(why)) => {
                    *row.cursor_composited.entry(why.clone()).or_default() += 1;
                }
                Some(CursorPlane::NotTaken(at)) => {
                    *row.cursor_not_taken.entry(at.clone()).or_default() += 1;
                }
                Some(CursorPlane::Hidden) => row.cursor_hidden += 1,
                None => {}
            }
            if let Some(vrr) = f.vrr {
                row.vrr_desired += usize::from(vrr.desired);
                row.vrr_applied += usize::from(vrr.applied);
            }
        }
        row
    }

    /// The frames that showed a cursor: on its plane, composited or not taken.
    pub(super) fn cursor_shown(&self) -> usize {
        self.cursor_plane
            + self.cursor_composited.values().sum::<usize>()
            + self.cursor_not_taken.values().sum::<usize>()
    }

    pub(super) fn not_taken(&self) -> usize {
        self.cursor_not_taken.values().sum()
    }

    /// The frames that composited the cursor for the plane policy's reason `why`.
    pub(super) fn cursor_composited_for(&self, why: &str) -> usize {
        self.cursor_composited.get(why).copied().unwrap_or(0)
    }

    /// The summary's row: `planes DP-2: frames 8640 | primary composited 8020, scanout 620 |
    /// overlays taken 3 of 5 (frames 2) | cursor plane 8600, composited 40 (HdrOutput 40),
    /// not-taken 0 | vrr wanted 0, applied 0`.
    pub(super) fn line(&self, head: &str) -> String {
        let named = |counts: &BTreeMap<String, usize>| {
            if counts.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    listed(counts.iter().map(|(k, n)| format!("{k} {n}")))
                )
            }
        };
        let mut line = format!(
            "planes {head}: frames {} | primary composited {}, scanout {} | overlays taken {} \
             of {} (frames {}) | cursor plane {}, composited {}{}, not-taken {}{}, hidden {} \
             | vrr wanted {}, applied {}",
            self.frames,
            self.composited,
            self.scanout,
            self.overlays_taken,
            self.overlays_wanted,
            self.overlay_frames,
            self.cursor_plane,
            self.cursor_composited.values().sum::<usize>(),
            named(&self.cursor_composited),
            self.not_taken(),
            named(&self.cursor_not_taken),
            self.cursor_hidden,
            self.vrr_desired,
            self.vrr_applied,
        );
        if self.without_columns > 0 {
            line += &format!(" | without plane columns {}", self.without_columns);
        }
        line
    }
}

/// The steps the run's helper marked (`marks.log`: `<UTC time> <mark>`), in CLOCK_MONOTONIC
/// through the run's clock.
#[derive(Clone, Debug, Default)]
struct Marks {
    marks: Vec<(i128, String)>,
    /// The clock that placed them, which places the log's events among them too.
    clock: Option<RunClock>,
}

/// A part of the run between a `<name> start` mark and its `<name> end` (or the run's end).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Section {
    from: i128,
    to: Option<i128>,
    /// The words of its end mark after `end`.
    end_words: String,
}

impl Section {
    fn holds(&self, t: u64) -> bool {
        let t = i128::from(t);
        t >= self.from && self.to.is_none_or(|to| t < to)
    }
}

impl Marks {
    fn of(text: &str, clock: RunClock) -> Result<Self, String> {
        let mut marks = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (time, mark) = line
                .split_once(' ')
                .ok_or_else(|| format!("marks.log: no mark in {line}"))?;
            let micros = utc_micros(time).ok_or_else(|| format!("marks.log: bad time {line}"))?;
            marks.push((clock.monotonic_ns_of_micros(micros), mark.to_owned()));
        }
        Ok(Self {
            marks,
            clock: Some(clock),
        })
    }

    /// The sections of `name`, in order.
    fn sections(&self, name: &str) -> Vec<Section> {
        let start = format!("{name} start");
        let end = format!("{name} end");
        let mut sections: Vec<Section> = Vec::new();
        for (t, mark) in &self.marks {
            if *mark == start {
                sections.push(Section {
                    from: *t,
                    to: None,
                    end_words: String::new(),
                });
            } else if let Some(words) = mark.strip_prefix(&end)
                && let Some(open) = sections.last_mut().filter(|s| s.to.is_none())
            {
                open.to = Some(*t);
                open.end_words = words.trim().to_owned();
            }
        }
        sections
    }
}

/// VRR's steps on a head in kokewm's log (m5a-s9 3.3: `vrr requested|prepared|queued|applied|
/// refused output=… value=…`, `vrr exit output=… reason=…`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct VrrSteps {
    requested: usize,
    prepared: usize,
    queued: usize,
    applied: usize,
    refused: usize,
    exits: BTreeMap<String, usize>,
    cooldown: usize,
}

pub(super) const VRR_STEPS: [&str; 5] = [
    "vrr requested",
    "vrr prepared",
    "vrr queued",
    "vrr applied",
    "vrr refused",
];

fn vrr_steps(events: &[LogEvent<'_>], head: &str) -> VrrSteps {
    let mut steps = VrrSteps::default();
    for e in events.iter().filter(|e| e.logged_in(KOKEWM_CORE)) {
        if e.field("output") != Some(head) {
            continue;
        }
        for (i, step) in VRR_STEPS.iter().enumerate() {
            if e.says(step) {
                let counter = match i {
                    0 => &mut steps.requested,
                    1 => &mut steps.prepared,
                    2 => &mut steps.queued,
                    3 => &mut steps.applied,
                    _ => &mut steps.refused,
                };
                *counter += 1;
            }
        }
        if e.says("vrr exit") {
            let reason = e.field("reason").unwrap_or("?").to_owned();
            *steps.exits.entry(reason).or_default() += 1;
        }
        if e.says("vrr cooldown") {
            steps.cooldown += 1;
        }
    }
    steps
}

impl VrrSteps {
    fn line(&self, head: &str) -> String {
        format!(
            "vrr {head}: requested {}, prepared {}, queued {}, applied {}, refused {} | exits {} \
             ({}) | cooldown re-entries {}",
            self.requested,
            self.prepared,
            self.queued,
            self.applied,
            self.refused,
            self.exits.values().sum::<usize>(),
            listed(self.exits.iter().map(|(k, n)| format!("{k} {n}"))),
            self.cooldown
        )
    }
}

/// The rank `p` % of the way from the first to the last of `sorted`, rounded (as
/// `baseline`'s tables rank them).
/// What an S9 run ran, as its `artifacts.txt` records it (m5a-s9 1.3).
pub(super) struct S9Artifacts<'a> {
    build: &'a str,
    commit: &'a str,
    kokewm: &'a str,
    kokectl: &'a str,
    config: &'a str,
    host: &'a str,
    smithay: &'a str,
}

pub(super) fn field<'a>(text: &'a str, key: &str) -> Result<&'a str, String> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(": "))
        .map(str::trim)
        .ok_or_else(|| format!("artifacts.txt has no {key}"))
}

pub(super) fn is_hex(text: &str, lens: &[usize]) -> bool {
    lens.contains(&text.len()) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl<'a> S9Artifacts<'a> {
    pub(super) fn parse(text: &'a str) -> Result<Self, String> {
        Ok(Self {
            build: field(text, "build")?,
            commit: field(text, "commit")?,
            kokewm: field(text, "kokewm sha256")?,
            kokectl: field(text, "kokectl sha256")?,
            config: field(text, "config sha256")?,
            host: field(text, "host build")?,
            smithay: field(text, "smithay")?,
        })
    }
}

/// The rows S9 needs passed on one build (m5a-plan 7.2–7.4, 7.6): S9-1's, S9-2's and S9-3's.
const S9_ROWS: [&str; 17] = [
    "s9-check",
    "s9-cursor",
    "s9-cursor-48",
    "s9-scanout",
    "s9-holds",
    "s9-feedback",
    "s9-capture",
    "s9-effects",
    "s9-hygiene",
    "s9-vrr",
    "s9-vrr-toggle",
    "s9-vrr-cursor",
    "s9-sched",
    "s9-hdr",
    "s9-edges",
    "s9-config",
    "s9-lost",
];

/// The summary of S9 over `runs` in the order they ran: each run's name, its build and
/// whether its report passed (m5a-plan 7.0, 7.6; m5a-s9 3.6). Only the rows of the last
/// build count, and S9 passes only when each of its rows passed on that build: a row that
/// passed on another build does not count. Its text and whether S9 passed.
pub(crate) fn session_summary(runs: &[(&str, Option<&str>, bool)]) -> (String, bool) {
    rows_summary("S9", "m5a-plan 7.6", "s9-", &S9_ROWS, runs)
}

/// The summary of the session `session` (S9, S10) of `rows` (the runs whose names start with
/// `prefix`) over `runs` in the order they ran, as `plan` says (one build's rows only): its
/// text and whether each row passed on the last build.
pub(super) fn rows_summary(
    session: &str,
    plan: &str,
    prefix: &str,
    rows: &[&str],
    runs: &[(&str, Option<&str>, bool)],
) -> (String, bool) {
    let ran: Vec<&(&str, Option<&str>, bool)> = runs
        .iter()
        .filter(|(run, ..)| run.starts_with(prefix))
        .collect();
    let Some(last) = ran.iter().rev().find_map(|(_, build, _)| *build) else {
        return (format!("{session}: no run of a known build"), false);
    };
    let mut lines = vec![format!("{session} rows on build {last} ({plan}):")];
    let mut missing = Vec::new();
    for &row in rows {
        let on_last: Vec<bool> = ran
            .iter()
            .filter(|(run, build, _)| *run == row && *build == Some(last))
            .map(|(.., passed)| *passed)
            .collect();
        let elsewhere: Vec<&str> = ran
            .iter()
            .filter(|(run, build, passed)| *run == row && *build != Some(last) && *passed)
            .filter_map(|(_, build, _)| *build)
            .collect();
        let verdict = match on_last.last() {
            Some(true) => "PASS".to_owned(),
            Some(false) => "FAIL".to_owned(),
            None if !elsewhere.is_empty() => format!(
                "not run on this build (passed on {}: does not count)",
                elsewhere.join(", ")
            ),
            None => "not run".to_owned(),
        };
        if on_last.last() != Some(&true) {
            missing.push(row);
        }
        lines.push(format!("  {row:<14} {verdict}"));
    }
    let passed = missing.is_empty();
    lines.push(if passed {
        format!("{session}: PASS on build {last}")
    } else {
        format!(
            "{session}: not passed on build {last}: {}",
            listed(missing.iter().copied())
        )
    });
    (lines.join("\n") + "\n", passed)
}

/// The first line of an S9 (and S10) run's report of its record `record`, and what is wrong
/// with it: the run's build, the staged host of the same build, hashes of their form,
/// Smithay's rev and kokeWM's patch of it.
pub(super) fn artifacts_line(record: &S9Artifacts<'_>, files: &RunFiles) -> (String, Vec<String>) {
    let mut problems = Vec::new();
    let run_build = files.build.as_deref().unwrap_or("unknown");
    if record.build != run_build {
        problems.push(format!("the run's build is {run_build}"));
    }
    if record.host != record.build {
        problems.push("the staged host is another build".to_owned());
    }
    if !is_hex(record.commit, &[40, 64]) {
        problems.push("the commit is not a commit's hash".to_owned());
    }
    for (what, sha) in [
        ("kokewm", record.kokewm),
        ("kokectl", record.kokectl),
        ("the configuration", record.config),
    ] {
        if !is_hex(sha, &[64]) {
            problems.push(format!("{what}'s sha256 is not one"));
        }
    }
    let smithay_ok = record
        .smithay
        .split_once(" patch sha256 ")
        .is_some_and(|(rev, patch)| is_hex(rev, &[40]) && is_hex(patch, &[64]));
    if !smithay_ok {
        problems.push("Smithay's rev and patch are not named".to_owned());
    }
    let line = format!(
        "artifacts (m5a-plan 7.0): build {} commit {} kokewm={} kokectl={} config={} smithay={} \
         (host build {})",
        record.build,
        record.commit,
        record.kokewm,
        record.kokectl,
        record.config,
        record.smithay,
        record.host
    );
    (line, problems)
}

impl Report {
    /// The artifacts of an S9 run (m5a-plan 7.0; m5a-s9 1.3), its report's first line:
    /// `artifacts.txt` of the run's build, hashes of their form, the staged host of the same
    /// build, Smithay's rev and kokeWM's patch of it.
    pub(super) fn check_s9_artifacts(&mut self, files: &RunFiles) {
        let text = "artifacts (m5a-plan 7.0): ";
        let Some(record) = &files.run_artifacts else {
            return self.require(false, format!("{text}no artifacts.txt"));
        };
        let record = match S9Artifacts::parse(record) {
            Ok(record) => record,
            Err(e) => return self.require(false, format!("{text}{e}")),
        };
        let (mut line, problems) = artifacts_line(&record, files);
        if !problems.is_empty() {
            line += &format!("; {}", problems.join("; "));
        }
        self.require(problems.is_empty(), line);
    }

    /// S9a's probe run (m5a-plan 7.1): the probe it ran is the one recorded beside it, it
    /// ended with 0, and its summary's pass line says PASS before its verdicts (K0's pass
    /// line: the seat, the pause without an ioctl, the resume, the restore and the census);
    /// its JSON is there.
    pub(super) fn check_k0(&mut self, files: &RunFiles) {
        let text = "artifacts (m5a-plan 7.1): ";
        match &files.run_artifacts {
            None => self.require(false, format!("{text}no artifacts.txt")),
            Some(record) => {
                let probe = field(record, "probe sha256");
                let recorded = field(record, "probe recorded sha256");
                let build = field(record, "build").unwrap_or("?");
                let ok =
                    matches!((&probe, &recorded), (Ok(a), Ok(b)) if a == b && is_hex(a, &[64]));
                self.require(
                    ok,
                    format!(
                        "{text}build {build}, the K0 probe sha256 {} (recorded {})",
                        probe.unwrap_or("?"),
                        recorded.unwrap_or("?")
                    ),
                );
            }
        }
        let pass = files
            .s9
            .k0_summary
            .as_deref()
            .and_then(|s| s.lines().rev().find(|l| l.starts_with("K0 pass line: ")))
            .map(str::to_owned);
        // The probe writes `K0 pass line: PASS (seat Pass, …)` or `… NOT PASSED (…)`.
        let passed = pass
            .as_deref()
            .and_then(|l| l.strip_prefix("K0 pass line: "))
            .and_then(|verdict| verdict.split_whitespace().next())
            == Some("PASS");
        self.require(
            passed,
            format!(
                "the K0 probe's pass line: {}",
                pass.as_deref()
                    .unwrap_or("no k0/summary.txt or no pass line")
            ),
        );
        self.require(
            files.s9.k0_json,
            format!(
                "the K0 probe's record k0/k0.json: {}",
                if files.s9.k0_json { "there" } else { "none" }
            ),
        );
        self.note(
            "the probe's tables (k0/k0.json) and what the user saw (the procedure's form) are \
             read by hand"
                .to_owned(),
        );
    }

    /// S9a's drm_info run (m5a-plan 7.1): the dump is an object of this machine's DRM
    /// devices, each by its node (`"/dev/dri/cardN": {…}`), whole.
    pub(super) fn check_drm_info(&mut self, files: &RunFiles) {
        let dump = files.s9.drm_info.as_deref().unwrap_or("").trim();
        let whole = dump.starts_with('{') && dump.ends_with('}');
        let devices = dump.matches("\"/dev/dri/card").count();
        self.require(
            whole && devices > 0,
            format!(
                "drm_info.json: {}",
                if dump.is_empty() {
                    "none".to_owned()
                } else if !whole {
                    "not a whole object".to_owned()
                } else {
                    format!("{devices} devices")
                }
            ),
        );
        self.note(
            "vrr_capable, the planes, SIZE_HINTS and IN_FORMATS against the recorded copy are \
             read by hand"
                .to_owned(),
        );
    }

    /// The checks of the S9 row `row` (m5a-plan 7.2–7.5; m5a-s9 3.2): from kokewm's `events`,
    /// the run's files and the run's `heads` in order. Every row gives each head's plane
    /// result summary.
    pub(super) fn check_s9_row(
        &mut self,
        row: S9Row,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        heads: &[&str],
    ) {
        let frames = match plane_frames(files.stats.as_deref().unwrap_or("")) {
            Ok(frames) => frames,
            Err(e) => return self.require(false, format!("the plane columns: {e}")),
        };
        let of =
            |head: &str| -> Vec<&PlaneFrame> { frames.iter().filter(|f| f.head == head).collect() };
        let rows: Vec<(&str, HeadPlanes)> =
            heads.iter().map(|&h| (h, HeadPlanes::of(of(h)))).collect();
        let with_columns = frames.iter().any(PlaneFrame::has_columns);
        self.require(
            with_columns || matches!(row, S9Row::Hygiene | S9Row::Config | S9Row::Sched),
            format!(
                "the plane columns of the stats (m5a-s9 3.3): {}",
                if with_columns {
                    "written"
                } else {
                    "none: this build writes no primary=, cursor= or vrr="
                }
            ),
        );
        for (head, planes) in &rows {
            self.note(planes.line(head));
        }
        let commands = files
            .kokectl_log
            .as_deref()
            .map(kokectl_log::commands)
            .unwrap_or_default();
        let marks = match (
            files.s9.marks.as_deref(),
            RunClock::of(files.clock.as_deref(), files.end_clock.as_deref()),
        ) {
            (None, _) => Ok(Marks::default()),
            (Some(text), Ok(clock)) => Marks::of(text, clock),
            (Some(_), Err(e)) => Err(format!("marks.log cannot be placed: {e}")),
        };
        let marks = match marks {
            Ok(marks) => marks,
            Err(e) => return self.require(false, e),
        };
        if !matches!(
            row,
            S9Row::Check | S9Row::Hygiene | S9Row::Config | S9Row::Sched | S9Row::Use
        ) {
            self.check_frames_evidence(&commands);
        }
        let dp2 = of(DP2);
        let planes = |head: &str| {
            rows.iter()
                .find(|(h, _)| *h == head)
                .map(|(_, p)| p.clone())
                .unwrap_or_default()
        };
        match row {
            S9Row::Check => {
                for (head, p) in &rows {
                    self.require(
                        p.cursor_plane > 0,
                        format!(
                            "{head}: the cursor on its plane ({} frames)",
                            p.cursor_plane
                        ),
                    );
                }
                self.check_status_vrr(&commands);
            }
            S9Row::Cursor => {
                for (head, p) in &rows {
                    let shown = p.cursor_shown();
                    self.require(
                        shown > 0 && p.cursor_plane * 2 > shown,
                        format!(
                            "{head}: the cursor on its plane in most frames that show it ({} of \
                             {shown}; not taken {})",
                            p.cursor_plane,
                            p.not_taken()
                        ),
                    );
                }
            }
            S9Row::Scanout => {
                for head in [DP2, DP4] {
                    let p = planes(head);
                    self.require(
                        p.scanout > 0,
                        format!(
                            "{head}: the primary plane scanned out ({} frames)",
                            p.scanout
                        ),
                    );
                }
                let overlays: usize = rows.iter().map(|(_, p)| p.overlay_frames).sum();
                self.require(
                    overlays > 0,
                    format!("an overlay taken at least once (12 の 8): {overlays} frames"),
                );
            }
            S9Row::Holds => {
                self.check_census_kept(&commands);
                let entries: usize = heads
                    .iter()
                    .map(|&h| {
                        of(h)
                            .windows(2)
                            .filter(|w| !w[0].scanout() && w[1].scanout())
                            .count()
                    })
                    .sum();
                self.note(format!(
                    "scanout entered {entries} times (the row asks for 50 fullscreen entries)"
                ));
            }
            S9Row::Feedback => {
                let feedback = files.s9.feedback.as_deref().unwrap_or("");
                let scanout_tranche = feedback.lines().any(|l| l.contains("scanout"));
                self.require(
                    scanout_tranche,
                    format!(
                        "feedback.log: the client got a scanout tranche ({})",
                        if feedback.is_empty() {
                            "no feedback.log"
                        } else if scanout_tranche {
                            "named"
                        } else {
                            "none named"
                        }
                    ),
                );
                let scanned: usize = [DP2, DP4].map(|h| planes(h).scanout).iter().sum();
                self.require(
                    scanned > 0,
                    format!("DP-2 or DP-4 scanned out after it: {scanned} frames"),
                );
            }
            S9Row::Capture => self.check_capture(&dp2, &marks),
            S9Row::Effects => {
                let kinds: Vec<bool> = dp2
                    .iter()
                    .filter(|f| f.primary.is_some())
                    .map(|f| f.scanout())
                    .collect();
                let first = kinds.iter().position(|&s| s);
                let stopped =
                    first.and_then(|i| kinds[i..].iter().position(|&s| !s).map(|j| i + j));
                let back = stopped.is_some_and(|i| kinds[i..].iter().any(|&s| s));
                self.require(
                    first.is_some() && stopped.is_some() && back,
                    format!(
                        "DP-2 scanned out, stopped for the effects and scanned out again: {}",
                        match (first, stopped, back) {
                            (None, ..) => "never scanned out",
                            (_, None, _) => "never stopped",
                            (.., false) => "not back after it stopped",
                            _ => "yes",
                        }
                    ),
                );
            }
            S9Row::Hygiene => {
                let census = commands
                    .iter()
                    .any(|c| c.args == "debug census" && c.exit == Some(0));
                self.require(census, format!("the census taken: {census}"));
                let print = files.s9.fingerprint.as_deref().unwrap_or("none");
                self.require_with(
                    print.lines().next() == Some("unchanged"),
                    format!(
                        "the desktop's fingerprint as at the session's start: {}",
                        print.lines().next().unwrap_or("none")
                    ),
                    print
                        .lines()
                        .skip(1)
                        .take(super::MAX_DETAILS)
                        .map(str::to_owned),
                );
            }
            S9Row::Vrr => {
                let steps = vrr_steps(events, DP2);
                self.note(steps.line(DP2));
                self.require(
                    steps.refused == 0,
                    format!("VRR refused: {}", steps.refused),
                );
                let p = planes(DP2);
                self.require(
                    p.vrr_applied > 0,
                    format!("DP-2: VRR applied ({} frames)", p.vrr_applied),
                );
                self.check_video_intervals(&dp2, &marks);
                self.check_vrr_exit(events, &marks);
            }
            S9Row::VrrToggle => {
                let steps = vrr_steps(events, DP2);
                self.note(steps.line(DP2));
                self.require(
                    steps.refused == 0,
                    format!("VRR refused: {}", steps.refused),
                );
                let locks = marks.sections("lock");
                let on: usize = locks
                    .iter()
                    .map(|s| {
                        dp2.iter()
                            .filter(|f| {
                                i128::from(f.t_render) >= s.from + VRR_LOCK_SETTLE_NS
                                    && s.holds(f.t_render)
                                    && f.applied()
                            })
                            .count()
                    })
                    .sum();
                self.require(
                    !locks.is_empty() && on == 0,
                    format!(
                        "VRR off while locked: {} locks, {on} frames with VRR applied",
                        locks.len()
                    ),
                );
            }
            S9Row::VrrCursor => self.check_still_flips(&dp2, &marks, true),
            S9Row::Sched => self.check_sched(files, &marks, heads),
            S9Row::Hdr => {
                let hdr = marks.sections("hdr");
                let within: Vec<&PlaneFrame> = dp2
                    .iter()
                    .copied()
                    .filter(|f| hdr.iter().any(|s| s.holds(f.t_render)))
                    .collect();
                let p = HeadPlanes::of(within.iter().copied());
                let hdr_cursor = p.cursor_composited.get("HdrOutput").copied().unwrap_or(0);
                self.require(
                    !hdr.is_empty() && p.scanout == 0 && p.cursor_plane == 0 && hdr_cursor > 0,
                    format!(
                        "DP-2 in HDR: no scanout ({}), the cursor composited for HdrOutput ({} \
                         of {} frames showing it)",
                        p.scanout,
                        hdr_cursor,
                        p.cursor_shown()
                    ),
                );
                let after = hdr.last().and_then(|s| s.to);
                self.check_back(&dp2, after, false, "after HDR");
                self.check_still_flips(&dp2, &marks, false);
            }
            S9Row::Edges => {
                let quiet: Vec<Section> = ["lock", "dpms"]
                    .iter()
                    .flat_map(|name| marks.sections(name))
                    .collect();
                let scanned: usize = frames
                    .iter()
                    .filter(|f| f.scanout() && quiet.iter().any(|s| s.holds(f.t_render)))
                    .count();
                self.require(
                    !quiet.is_empty() && scanned == 0,
                    format!(
                        "no scanout while locked or powered off: {} sections, {scanned} frames",
                        quiet.len()
                    ),
                );
                let last = quiet.iter().filter_map(|s| s.to).max();
                self.check_back(&dp2, last, true, "after the edges");
                self.check_vrr_wanted_on_dp2_alone(&frames);
                self.check_census_kept(&commands);
                if !marks.sections("output-off").is_empty() {
                    self.note(
                        "DP-4 went off by kokectl in place of its cable: hotplug is untried \
                         (m5a-plan 7.0; the L2 hotplug tests cover it)"
                            .to_owned(),
                    );
                }
            }
            S9Row::Config => self.check_config(events, files, &marks),
            S9Row::Lost => {
                let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref());
                self.check_after_rebuilds(events, &frames, heads, clock.ok());
            }
            S9Row::Use => {
                let censuses = census_answers(&commands);
                self.note(format!("censuses taken: {}", censuses.len()));
            }
        }
    }

    /// 3 の 33: the `debug frames` the user asked during the run, the taken planes' columns
    /// with them; the last one's lines are the details.
    fn check_frames_evidence(&mut self, commands: &[KokectlCommand]) {
        let frames = commands
            .iter()
            .rfind(|c| c.args == "debug frames" && c.exit == Some(0));
        self.require_with(
            frames.is_some(),
            format!(
                "kokectl debug frames asked (the taken planes' columns, 3 の 33): {}",
                if frames.is_some() { "yes" } else { "no" }
            ),
            frames
                .map(|c| c.answer.clone())
                .unwrap_or_default()
                .into_iter()
                .take(super::MAX_DETAILS),
        );
    }

    /// s9-check: `kokectl output status` says DP-2's VRR is on demand, and no other head's.
    fn check_status_vrr(&mut self, commands: &[KokectlCommand]) {
        let Some(status) = commands
            .iter()
            .rfind(|c| c.args == "output status" && c.exit == Some(0))
        else {
            return self.require(false, "kokectl output status: not answered".to_owned());
        };
        let vrr_of = |head: &str| {
            let mut within = false;
            for line in &status.answer {
                let first = line.split([' ', ':']).next().unwrap_or("");
                if [DP2, DP4, HDMI].contains(&first) {
                    within = first == head;
                } else if within && let Some(vrr) = line.trim().strip_prefix("vrr:") {
                    return Some(vrr.trim().to_owned());
                }
            }
            None
        };
        let dp2 = vrr_of(DP2);
        let others: Vec<String> = [DP4, HDMI]
            .iter()
            .filter_map(|&h| {
                vrr_of(h)
                    .filter(|v| v.starts_with("on-demand"))
                    .map(|_| h.to_owned())
            })
            .collect();
        self.require(
            dp2.as_deref().is_some_and(|v| v.starts_with("on-demand")) && others.is_empty(),
            format!(
                "kokectl output status: DP-2 vrr {}, on demand elsewhere: {}",
                dp2.as_deref().unwrap_or("not said"),
                if others.is_empty() {
                    "none".to_owned()
                } else {
                    others.join(", ")
                }
            ),
        );
    }

    /// The census at the run's start and its end the same in the kinds the scanout holds
    /// count in (m5a-s9 3.2 (d), `Unchanged`).
    fn check_census_kept(&mut self, commands: &[KokectlCommand]) {
        let censuses: Vec<census::Census> = census_answers(commands)
            .into_iter()
            .map(|c| c.census)
            .collect();
        let text = "the census of the holds as at the start (m5a-s9 3.2 (d))";
        let (Some(first), Some(last)) = (censuses.first(), censuses.last()) else {
            return self.require(false, format!("{text}: no census"));
        };
        if censuses.len() < 2 {
            return self.require(false, format!("{text}: one census only"));
        }
        let changed: Vec<String> = census::changes(first, last)
            .into_iter()
            .filter(|c| {
                HOLD_KINDS
                    .iter()
                    .any(|k| c.name == *k || (k.ends_with('.') && c.name.starts_with(k)))
            })
            .map(|c| c.named())
            .collect();
        self.require_with(
            changed.is_empty(),
            format!("{text}: {} kinds changed", changed.len()),
            changed,
        );
    }

    /// s9-capture: each of grim's shots (plain and with the cursor; the helper marks each from
    /// its start to its end) rides a composited frame of DP-2, with the cursor composited
    /// for EmbeddedCapture when the shot embeds it; every shot succeeded; DP-2 is back after
    /// the last. Between the shots no capture is left, so DP-2 may scan out there (a
    /// screenshot rides only the frame that takes it, an image-copy session stops the planes
    /// only while it lives).
    fn check_capture(&mut self, dp2: &[&PlaneFrame], marks: &Marks) {
        for (name, cursor) in [("capture", false), ("capture-cursor", true)] {
            let sections = marks.sections(name);
            for s in &sections {
                if !s.end_words.is_empty() {
                    self.note(format!("{name}: {}", s.end_words));
                }
            }
            let shots = marks.sections(&format!("{name}-shot"));
            let taken: Vec<&Section> = shots
                .iter()
                .filter(|s| s.end_words.split_whitespace().next() == Some("ok"))
                .collect();
            self.require(
                taken.len() >= CAPTURE_SHOTS,
                format!(
                    "{name}: grim's shots that succeeded {} of {} (needs {CAPTURE_SHOTS})",
                    taken.len(),
                    shots.len()
                ),
            );
            let rides = |f: &PlaneFrame| {
                f.primary == Some(Primary::Composited)
                    && (!cursor
                        || matches!(&f.cursor, Some(CursorPlane::Composited(why))
                            if why == "EmbeddedCapture"))
            };
            let within: Vec<&PlaneFrame> = dp2
                .iter()
                .copied()
                .filter(|f| taken.iter().any(|s| s.holds(f.t_render)))
                .collect();
            let ridden = taken
                .iter()
                .filter(|s| within.iter().any(|f| s.holds(f.t_render) && rides(f)))
                .count();
            let p = HeadPlanes::of(within.iter().copied());
            self.require(
                !taken.is_empty() && ridden == taken.len(),
                format!(
                    "{name}: each shot on a composited frame of DP-2{}: {ridden} of {} shots \
                     (DP-2's frames within the shots: composited {}, scanout {}, cursor \
                     composited for EmbeddedCapture {}, on its plane {})",
                    if cursor {
                        " with the cursor composited for EmbeddedCapture"
                    } else {
                        ""
                    },
                    taken.len(),
                    p.composited,
                    p.scanout,
                    p.cursor_composited
                        .get("EmbeddedCapture")
                        .copied()
                        .unwrap_or(0),
                    p.cursor_plane
                ),
            );
            let after = sections.last().and_then(|s| s.to);
            self.check_back(dp2, after, false, &format!("after {name}"));
        }
    }

    /// DP-2 scanned out and its cursor on its plane (and VRR applied, if `vrr`) after the
    /// time `after`.
    fn check_back(&mut self, dp2: &[&PlaneFrame], after: Option<i128>, vrr: bool, what: &str) {
        let Some(after) = after else {
            return self.require(false, format!("DP-2 {what}: no end marked"));
        };
        let later: Vec<&PlaneFrame> = dp2
            .iter()
            .copied()
            .filter(|f| i128::from(f.t_render) >= after)
            .collect();
        let p = HeadPlanes::of(later.iter().copied());
        let back = p.scanout > 0 && p.cursor_plane > 0 && (!vrr || p.vrr_applied > 0);
        let mut text = format!(
            "DP-2 back {what}: scanout {}, cursor plane {}",
            p.scanout, p.cursor_plane
        );
        if vrr {
            text += &format!(", VRR applied {}", p.vrr_applied);
        }
        self.require(back, text);
    }

    /// m5a-plan 4.6: VRR is wanted on DP-2 alone (the others are not capable).
    fn check_vrr_wanted_on_dp2_alone(&mut self, frames: &[PlaneFrame]) {
        let elsewhere: BTreeMap<&str, usize> = frames
            .iter()
            .filter(|f| f.head != DP2 && f.vrr.is_some_and(|v| v.desired))
            .fold(BTreeMap::new(), |mut m, f| {
                *m.entry(f.head.as_str()).or_default() += 1;
                m
            });
        self.require(
            elsewhere.is_empty(),
            format!(
                "VRR wanted on DP-2 alone: elsewhere {}",
                if elsewhere.is_empty() {
                    "none".to_owned()
                } else {
                    listed(elsewhere.iter().map(|(h, n)| format!("{h} {n}")))
                }
            ),
        );
    }

    /// s9-vrr (2.1 の 6): the flip interval table of DP-2 under VRR during the 60 fps video,
    /// 95 % of the intervals within 16.67 ± 1 ms.
    fn check_video_intervals(&mut self, dp2: &[&PlaneFrame], marks: &Marks) {
        let videos = marks.sections("video");
        let mut shown: Vec<u64> = dp2
            .iter()
            .filter(|f| f.applied() && videos.iter().any(|s| s.holds(f.t_render)))
            .filter_map(|f| f.shown)
            .collect();
        shown.sort_unstable();
        let mut intervals: Vec<u64> = shown.windows(2).map(|w| w[1] - w[0]).collect();
        let near = intervals
            .iter()
            .filter(|&&i| i.abs_diff(VIDEO_INTERVAL_NS) <= VIDEO_TOLERANCE_NS)
            .count();
        intervals.sort_unstable();
        let share = if intervals.is_empty() {
            0.0
        } else {
            near as f64 / intervals.len() as f64
        };
        let at = |p| rank(&intervals, p).map_or("-".to_owned(), |ns: u64| ms(ns as i64));
        self.require(
            !intervals.is_empty() && share >= VIDEO_SHARE,
            format!(
                "vrr DP-2 video ({} sections): intervals {}, p50 {} ms, p95 {} ms, max {} ms, \
                 within 16.67±1 ms {:.1} % (needs 95 %)",
                videos.len(),
                intervals.len(),
                at(50),
                at(95),
                at(100),
                share * 100.0
            ),
        );
    }

    /// s9-vrr: VRR goes off on DP-2 500 ± 100 ms after each video ended (4.6's debounce).
    fn check_vrr_exit(&mut self, events: &[LogEvent<'_>], marks: &Marks) {
        let Some(clock) = marks.clock else {
            return self.require(false, "VRR off after the video: no video marked".to_owned());
        };
        let offs: Vec<i128> = events
            .iter()
            .filter(|e| {
                e.logged_in(KOKEWM_CORE)
                    && e.says("vrr applied")
                    && e.field("output") == Some(DP2)
                    && e.field("value") == Some("off")
            })
            .filter_map(|e| Some(clock.monotonic_ns_of_micros(e.micros()?)))
            .collect();
        let waits: Vec<Option<i128>> = marks
            .sections("video")
            .iter()
            .filter_map(|s| s.to)
            .map(|end| offs.iter().find(|&&t| t >= end).map(|t| t - end))
            .collect();
        let ok = !waits.is_empty()
            && waits
                .iter()
                .all(|w| w.is_some_and(|w| (w - VRR_EXIT_NS).abs() <= VRR_EXIT_TOLERANCE_NS));
        self.require(
            ok,
            format!(
                "VRR off 500 ± 100 ms after each video: {}",
                listed(waits.iter().map(|w| match w {
                    Some(w) => format!("{} ms", ms(*w as i64)),
                    None => "never".to_owned(),
                }))
            ),
        );
    }

    /// s9-vrr-cursor (and s9-hdr's): while the screen is still and the cursor moves, DP-2
    /// flips at most at VRR's lowest rate (2.1 の 7): at most 48 Hz × the seconds + 1. As the
    /// user keeps the cursor moving through the section, it flips at least once and never
    /// waits longer than that rate's period and [`STILL_WAIT_ALLOWANCE_NS`] (from the
    /// section's start to its first flip, between flips, from its last flip to the end): the
    /// cursor may be late, not stuck. Each movement's own wait needs V4's columns. `needed`
    /// asks for at least one still section.
    fn check_still_flips(&mut self, dp2: &[&PlaneFrame], marks: &Marks, needed: bool) {
        let stills = marks.sections("still");
        if stills.is_empty() {
            if needed {
                self.require(false, "still sections: none marked".to_owned());
            }
            return;
        }
        let longest_ns = 1_000_000_000 / i128::from(DP2_VRR_MIN_HZ) + STILL_WAIT_ALLOWANCE_NS;
        for s in &stills {
            let Some(to) = s.to else {
                self.require(false, "a still section without its end".to_owned());
                continue;
            };
            let seconds = (to - s.from) as f64 / 1e9;
            let mut flips: Vec<i128> = dp2
                .iter()
                .filter_map(|f| f.shown.filter(|&t| s.holds(t)).map(i128::from))
                .collect();
            flips.sort_unstable();
            let most = (DP2_VRR_MIN_HZ as f64 * seconds).floor() as usize + 1;
            self.require(
                !flips.is_empty() && flips.len() <= most,
                format!(
                    "DP-2 still for {seconds:.1} s with the cursor moving: {} flips (at least 1, \
                     at most {most})",
                    flips.len()
                ),
            );
            let edges: Vec<i128> = std::iter::once(s.from)
                .chain(flips)
                .chain(std::iter::once(to))
                .collect();
            let longest = edges.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0);
            self.require(
                longest <= longest_ns,
                format!(
                    "DP-2 still: the longest wait {} ms of the {seconds:.1} s between its start, \
                     its flips and its end (at most {} ms)",
                    ms(longest as i64),
                    ms(longest_ns as i64)
                ),
            );
        }
        self.note(
            "DP-2 still: per-movement latency not verified (V4): each movement's wait from its \
             input to its flip needs V4's columns"
                .to_owned(),
        );
    }

    /// s9-sched (2.1 の 8): the A/B of the scheduler's prediction by head, its sections from
    /// the marks, judged by [`sched_ab`]: from the clients' commits (J-1801), and failed for
    /// a head short of flips or of client commits on them in a setting, whose A/B has no
    /// verdict (J-1800).
    fn check_sched(&mut self, files: &RunFiles, marks: &Marks, heads: &[&str]) {
        let lines = match stats_log::parse_tty(files.stats.as_deref().unwrap_or("")) {
            Ok(lines) => lines,
            Err(e) => return self.require(false, format!("stats.log: {e}")),
        };
        let mut bounds: Vec<(i128, Option<Setting>)> = marks
            .marks
            .iter()
            .filter_map(|(t, m)| match m.as_str() {
                "sched on" => Some((*t, Some(Setting::On))),
                "sched off" => Some((*t, Some(Setting::Off))),
                "sched end" => Some((*t, None)),
                _ => None,
            })
            .collect();
        bounds.sort_by_key(|(t, _)| *t);
        let sections: Vec<sched_ab::Section> = bounds
            .windows(2)
            .filter_map(|w| {
                w[0].1.map(|setting| sched_ab::Section {
                    from: w[0].0,
                    to: w[1].0,
                    setting,
                })
            })
            .collect();
        let count = |setting: Setting| sections.iter().filter(|s| s.setting == setting).count();
        self.require(
            count(Setting::On) >= 4 && count(Setting::Off) >= 4,
            format!(
                "the A/B's sections (sched on and off, m5a-s9 2.2): on {}, off {}",
                count(Setting::On),
                count(Setting::Off)
            ),
        );
        for &head in heads {
            let of_head: Vec<TtyFrameLine> = lines
                .iter()
                .filter(|l| l.output.as_deref() == Some(head))
                .cloned()
                .collect();
            let ab = HeadAb::of(head, &of_head, &sections, refresh_ns(head));
            self.note(ab.on.line(head, Setting::On));
            self.note(ab.off.line(head, Setting::Off));
            if let Some(why) = ab.too_few_samples() {
                self.require(false, format!("the scheduler's A/B (2.1 の 8): {why}"));
            }
            for v in ab.verdicts() {
                let text = format!("the scheduler's A/B (2.1 の 8): {}", v.text);
                if ab.enough_samples() {
                    self.require(v.passed, text);
                } else {
                    self.note(format!("{text} (no verdict: too few samples)"));
                }
            }
        }
    }

    /// s9-config (m5a-plan 4.8; m5a-s9 3.2 (e)): each section logged a configuration's
    /// TEST (`config test result=…`), and no modeset of a section came before its first TEST
    /// (each section on its own: cp-m5a-2-review B4-6).
    fn check_config(&mut self, events: &[LogEvent<'_>], files: &RunFiles, marks: &Marks) {
        let sections = marks.sections("config");
        let Some(clock) = marks.clock.filter(|_| !sections.is_empty()) else {
            return self.require(false, "the configuration tests: none marked".to_owned());
        };
        let tests: Vec<(i128, &LogEvent<'_>)> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("config test"))
            .filter_map(|e| Some((clock.monotonic_ns_of_micros(e.micros()?), e)))
            .filter(|(t, _)| {
                sections
                    .iter()
                    .any(|s| s.holds(u64::try_from(*t).unwrap_or(0)))
            })
            .collect();
        let lines = stats_log::parse_tty(files.stats.as_deref().unwrap_or("")).unwrap_or_default();
        let mut untested = 0;
        let mut modesets_before = 0;
        for section in &sections {
            let first_test = tests
                .iter()
                .map(|(t, _)| *t)
                .filter(|t| section.holds(u64::try_from(*t).unwrap_or(0)))
                .min();
            if first_test.is_none() {
                untested += 1;
            }
            modesets_before += lines
                .iter()
                .filter(|l| {
                    l.flip.modeset
                        && section.holds(l.frame.t_render)
                        && first_test.is_none_or(|t| i128::from(l.frame.t_render) < t)
                })
                .count();
        }
        self.require(
            untested == 0 && modesets_before == 0,
            format!(
                "the configuration tests (4.8): {} logged in {} section(s), sections without \
                 one {untested}, modesets before their section's first {modesets_before}",
                tests.len(),
                sections.len(),
            ),
        );
        let refused = tests
            .iter()
            .filter(|(_, e)| e.field("result").is_some_and(|r| r.starts_with("refused")))
            .count();
        if refused == 0 {
            self.note(
                "KMS refused no configuration: the refusals are FakeKms's L2's (m5a-plan 7.4)"
                    .to_owned(),
            );
        }
    }

    /// s9-lost (m5a-plan 7.4): after each rebuild (`gpu recovered`), each head's first frame
    /// with plane columns is composited; after the last, DP-2's planes and VRR come back.
    fn check_after_rebuilds(
        &mut self,
        events: &[LogEvent<'_>],
        frames: &[PlaneFrame],
        heads: &[&str],
        clock: Option<RunClock>,
    ) {
        let Some(clock) = clock else {
            return self.require(
                false,
                "the rebuilds cannot be placed among the frames".to_owned(),
            );
        };
        let rebuilds: Vec<i128> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("gpu recovered"))
            .filter_map(|e| Some(clock.monotonic_ns_of_micros(e.micros()?)))
            .collect();
        let mut firsts = Vec::new();
        for &at in &rebuilds {
            for &head in heads {
                let first = frames
                    .iter()
                    .filter(|f| f.head == head && i128::from(f.t_render) >= at)
                    .find(|f| f.primary.is_some());
                firsts.push((head, first.map(|f| !f.scanout())));
            }
        }
        let bad: Vec<String> = firsts
            .iter()
            .filter(|(_, composited)| *composited != Some(true))
            .map(|(head, composited)| {
                format!(
                    "{head}: {}",
                    if composited.is_some() {
                        "scanned out"
                    } else {
                        "no frame"
                    }
                )
            })
            .collect();
        self.require_with(
            !rebuilds.is_empty() && bad.is_empty(),
            format!(
                "each head's first frame after each of {} rebuilds composited",
                rebuilds.len()
            ),
            bad,
        );
        let dp2: Vec<&PlaneFrame> = frames.iter().filter(|f| f.head == DP2).collect();
        self.check_back(
            &dp2,
            rebuilds.last().copied(),
            true,
            "after the last rebuild",
        );
    }
}

/// The censuses of the run's kokectl, in order.
pub(super) fn census_answers(commands: &[KokectlCommand]) -> Vec<TimedCensus> {
    commands
        .iter()
        .filter(|c| c.args == "debug census" && c.exit == Some(0))
        .filter_map(|c| {
            Some(TimedCensus {
                at: utc_micros(&c.time),
                census: census::parse(&c.answer.join("\n")).ok()?,
            })
        })
        .collect()
}

/// A census kokectl answered, with when kokectl.log has it (UTC µs; `None` for a time it
/// cannot read).
pub(super) struct TimedCensus {
    pub(super) at: Option<i64>,
    pub(super) census: census::Census,
}

/// The refresh interval of `head` as S9 drives it (DP-2 at 144 Hz, the others at 60 Hz),
/// where its plans do not say it (2.1 の 8: the longest wait a p99 may add).
fn refresh_ns(head: &str) -> i64 {
    if head == DP2 { 6_944_444 } else { 16_666_667 }
}

#[cfg(test)]
mod tests {
    use super::{S9Row, plane_frames, session_summary};
    use crate::tty_report::color::{Shown, Switch};
    use crate::tty_report::device_loss::ExpectedLosses;
    use crate::tty_report::exercise::HdrSteps;
    use crate::tty_report::kokewm_log::utc_micros;
    use crate::tty_report::run_dir::{RunFiles, S9Files};
    use crate::tty_report::tests::{BUILD, desk_heads, m2, m2_log};
    use crate::tty_report::{DESK_60_HZ, DESK_144_HZ, Expectations, Report, RunEnd, RunKind};

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const SHA: &str = "aa8a1e5b9f0fd4b4e1b1c3c9f0f5d1e6c0d7a9b8e2f3a4b5c6d7e8f9a0b1c2d3";
    const SMITHAY: &str = "8a270232f1bfc416c781273c98a3f52a812a0bba";
    /// The M2 fixtures' log starts at 01:15:00 UTC on 2026-10-05: CLOCK_MONOTONIC 0 here.
    const T0: &str = "2026-10-05T01:15:00.000000Z";
    const MS: u64 = 1_000_000;
    const S: u64 = 1_000_000_000;

    /// `artifacts.txt` of an S9 run of the build `build`.
    fn artifacts(build: &str) -> String {
        format!(
            "build: {build}\ncommit: {COMMIT}\nkokewm sha256: {SHA}\nconfig sha256: {SHA}\n\
             host build: {build}\nKokeSdkApi: 2\nkokectl sha256: {SHA}\nsmithay: {SMITHAY} \
             patch sha256 {SHA}\n"
        )
    }

    /// The clock line `seconds` after T0, with CLOCK_MONOTONIC at `seconds`.
    fn clock(seconds: u64) -> String {
        let realtime = i128::from(utc_micros(T0).unwrap()) * 1000 + i128::from(seconds * S);
        format!("clock: realtime_ns={realtime} monotonic_ns={}", seconds * S)
    }

    /// The UTC time `ns` after T0 (within the hour), as the helper and kokewm write it.
    fn at(ns: u64) -> String {
        let micros = ns / 1000;
        let seconds = micros / 1_000_000;
        format!(
            "2026-10-05T01:{:02}:{:02}.{:06}Z",
            15 + seconds / 60,
            seconds % 60,
            micros % 1_000_000
        )
    }

    /// A mark of the helper at `ns`.
    fn mark(ns: u64, words: &str) -> String {
        format!("{} {words}\n", at(ns))
    }

    /// A kokewm line of `kokewm_core::app::vrr` at `ns`.
    fn vrr_line(ns: u64, words: &str) -> String {
        format!("{}  INFO kokewm_core::app::vrr: {words}", at(ns))
    }

    /// One frame of the synthetic stats: its head, its render's start (ns), its commit to
    /// its flip (ns) and its plane columns.
    #[derive(Clone)]
    struct Frame {
        head: &'static str,
        t: u64,
        shown_after: u64,
        /// How long before kokeWM's commit the client committed what the frame shows first
        /// (`t_client_commit=`), if it tells.
        client_lead: Option<u64>,
        columns: String,
    }

    fn frame(head: &'static str, t: u64, columns: &str) -> Frame {
        Frame {
            head,
            t,
            shown_after: 2 * MS,
            client_lead: Some(0),
            columns: columns.to_owned(),
        }
    }

    /// The stats of `frames`, each head counting its own seq and vblanks from its first
    /// frame, a modeset.
    fn stats(frames: &[Frame]) -> String {
        let mut seqs: std::collections::BTreeMap<&str, u64> = Default::default();
        let mut text = String::new();
        for f in frames {
            let seq = seqs.entry(f.head).or_default();
            *seq += 1;
            let commit = f.t + MS;
            let client = f
                .client_lead
                .map(|lead| format!(" t_client_commit={}", commit - lead))
                .unwrap_or_default();
            text += &format!(
                "output={} seq={seq} t_render={} t_commit={commit} t_frame_done={} \
                 outcome=submitted work_at_done=1 in_flight=1 vblank_seq={} in_fence=pending{} \
                 gpu_done=1{client} {} wakeups=2\n",
                f.head,
                f.t,
                commit + f.shown_after,
                1000 + *seq,
                if *seq == 1 { " modeset=1" } else { "" },
                f.columns
            );
        }
        text
    }

    /// `n` frames of each head from `from` (ns) `step` ns apart, with `columns` (by head).
    fn run_of(from: u64, n: u64, step: u64, columns: impl Fn(&str, u64) -> String) -> Vec<Frame> {
        let mut frames = Vec::new();
        for i in 0..n {
            for head in ["HDMI-A-2", "DP-2", "DP-4"] {
                let t = from + i * step;
                frames.push(frame(head, t, &columns(head, t)));
            }
        }
        frames
    }

    /// A clean frame's columns: composited, the cursor on its plane, VRR off.
    const PLAIN: &str = "primary=composited overlays=0/0 cursor=plane vrr=off/off/off/off";

    /// The files of an S9 run `run` on this machine's heads (DP-2 at `dp2_mhz`), with
    /// `frames`, the helper's `marks`, the run's `kokectl.log` and `middle` among kokewm's
    /// lines.
    fn s9_with(
        run: &str,
        dp2_mhz: u32,
        frames: &[Frame],
        marks: &str,
        kokectl: &str,
        middle: &[String],
    ) -> RunFiles {
        RunFiles {
            kokewm_log: Some(m2_log(&desk_heads(dp2_mhz), middle)),
            stats: Some(stats(frames)),
            run_artifacts: Some(artifacts(BUILD)),
            clock: Some(clock(0)),
            end_clock: Some(clock(300)),
            kokectl_log: Some(kokectl.to_owned()),
            s9: S9Files {
                marks: Some(marks.to_owned()),
                ..S9Files::default()
            },
            ..m2(run, dp2_mhz, 0)
        }
    }

    fn s9(run: &str, frames: &[Frame], marks: &str, kokectl: &str) -> RunFiles {
        s9_with(run, 143_998, frames, marks, kokectl, &[])
    }

    /// The kokectl.log of `commands`, each `(time ns, args, answer)` with exit 0.
    fn kokectl(commands: &[(u64, &str, &str)]) -> String {
        commands
            .iter()
            .map(|(t, args, answer)| {
                let mut text = format!("{} exit=0 kokectl {args}\n", at(*t));
                for line in answer.lines() {
                    text += &format!("  | {line}\n");
                }
                text
            })
            .collect()
    }

    const CENSUS: &str = "clients 5 0\napp.scanout_holds 0 0\ngpu.image.dmabuf 4 33177600\n";
    const FRAMES: &str = "DP-2 frame 120 point 120 planes primary=scanout cursor=plane";

    /// The line of `report` that starts (after its verdict) with `text`, with its verdict.
    fn line(report: &Report, text: &str) -> (String, String) {
        let all = report.to_string();
        let found = all
            .lines()
            .find(|l| l.len() > 8 && l[8..].starts_with(text))
            .unwrap_or_else(|| panic!("no {text} in {all}"));
        (found[..6].trim().to_owned(), found[8..].to_owned())
    }

    fn passed(report: &Report, text: &str) -> bool {
        line(report, text).0 == "ok"
    }

    /// The runs of S9a and S9 as m5a-plan 7.1–7.5 have them: S9a's drm_info and probe on
    /// their own, its baseline as S7a's; every S9 run on the three heads with DP-2 at 144 Hz
    /// but s9-hdr's at 60 Hz (HDR's rule), ended by the exit binding but the check and the
    /// hygiene run, each with its row; s9-lost with the user's three losses.
    #[test]
    fn the_s9_runs_expect_their_rows() {
        let e = |run: &str| Expectations::of(run).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(e("s9a-info").kind, RunKind::DrmInfo);
        assert_eq!(e("s9a-probe").kind, RunKind::K0);
        let baseline = e("s9a-baseline");
        assert_eq!(baseline, e("s7a-baseline"));
        for (run, row) in [
            ("s9-check", S9Row::Check),
            ("s9-cursor", S9Row::Cursor),
            ("s9-cursor-48", S9Row::Cursor),
            ("s9-scanout", S9Row::Scanout),
            ("s9-holds", S9Row::Holds),
            ("s9-feedback", S9Row::Feedback),
            ("s9-capture", S9Row::Capture),
            ("s9-effects", S9Row::Effects),
            ("s9-hygiene", S9Row::Hygiene),
            ("s9-vrr", S9Row::Vrr),
            ("s9-vrr-toggle", S9Row::VrrToggle),
            ("s9-vrr-cursor", S9Row::VrrCursor),
            ("s9-sched", S9Row::Sched),
            ("s9-hdr", S9Row::Hdr),
            ("s9-edges", S9Row::Edges),
            ("s9-config", S9Row::Config),
            ("s9-lost", S9Row::Lost),
            ("s9-use", S9Row::Use),
        ] {
            let expected = e(run);
            assert_eq!(expected.s9, Some(row), "{run}");
            assert_eq!(expected.kind, RunKind::Frames, "{run}");
            let own_end = matches!(run, "s9-check" | "s9-hygiene");
            assert_eq!(
                expected.end,
                if own_end {
                    RunEnd::Exits
                } else {
                    RunEnd::Binding
                },
                "{run}"
            );
            let heads = if run == "s9-hdr" {
                DESK_60_HZ
            } else {
                DESK_144_HZ
            };
            assert_eq!(expected.heads, Some(heads), "{run}");
            assert_eq!(
                expected.losses,
                if run == "s9-lost" {
                    ExpectedLosses::ByHand(3)
                } else {
                    ExpectedLosses::None
                },
                "{run}"
            );
        }
        assert_eq!(
            e("s9-hdr").hdr,
            Some(HdrSteps {
                from_the_start: false,
                kokectl: &[
                    ("output DP-2 hdr on", 0, ""),
                    ("output DP-2 hdr off", 0, "")
                ],
                switches: &[Switch::Done(Shown::Hdr), Switch::Done(Shown::Sdr)],
                restore: &[],
            })
        );
        assert!(e("s9-scanout").hdr.is_none());
    }

    /// m5a-plan 7.0 (m5a-s9 1.3): an S9 report's first line is what the run ran, its build
    /// the run's, with kokectl's sha256 and Smithay's rev and patch; another build's record,
    /// one without Smithay or of a malformed hash fails it.
    #[test]
    fn the_first_line_binds_the_build_and_the_config() {
        let frames = run_of(S, 10, 10 * MS, |_, _| PLAIN.to_owned());
        let files = s9("s9-use", &frames, "", "");
        let report = Report::of(&files).unwrap();
        let first = report.to_string().lines().nth(1).unwrap().to_owned();
        assert!(
            first.starts_with(&format!(
                "  ok    artifacts (m5a-plan 7.0): build {BUILD} commit {COMMIT} kokewm={SHA} \
                 kokectl={SHA} config={SHA} smithay={SMITHAY} patch sha256 {SHA}"
            )),
            "{report}"
        );
        for (why, record) in [
            ("another build", artifacts("fedcba987654-0-0")),
            (
                "no smithay",
                artifacts(BUILD).replace(&format!("smithay: {SMITHAY} patch sha256 {SHA}\n"), ""),
            ),
            (
                "a cut kokectl sha256",
                artifacts(BUILD).replace(&format!("kokectl sha256: {SHA}"), "kokectl sha256: ab"),
            ),
        ] {
            let report = Report::of(&RunFiles {
                run_artifacts: Some(record),
                ..files.clone()
            })
            .unwrap();
            let first = report.to_string().lines().nth(1).unwrap().to_owned();
            assert!(
                first.starts_with("  FAIL  artifacts (m5a-plan 7.0): "),
                "{why}: {report}"
            );
        }
    }

    /// A clean s9-scanout passes: DP-2 and DP-4 scanned out, an overlay taken, the taken
    /// planes' columns asked; each head's plane result summary is a note.
    #[test]
    fn a_clean_s9_scanout_passes_with_its_plane_summary() {
        let frames = run_of(S, 20, 10 * MS, |head, t| {
            let primary = if head != "HDMI-A-2" && t >= 1100 * MS {
                "scanout"
            } else {
                "composited"
            };
            let overlays = if head == "DP-2" && t >= 1150 * MS {
                "1/1"
            } else {
                "0/0"
            };
            format!("primary={primary} overlays={overlays} cursor=plane vrr=off/off/off/off")
        });
        let files = s9(
            "s9-scanout",
            &frames,
            "",
            &kokectl(&[(10 * S, "debug frames", FRAMES)]),
        );
        let report = Report::of(&files).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        assert!(
            text.contains(
                "  note  planes DP-2: frames 20 | primary composited 10, scanout 10 | overlays \
                 taken 5 of 5 (frames 5) | cursor plane 20, composited 0, not-taken 0, hidden 0 \
                 | vrr wanted 0, applied 0"
            ),
            "{text}"
        );
        assert!(passed(&report, "kokectl debug frames asked"));
        for (why, broken) in [
            (
                "no overlay",
                RunFiles {
                    stats: Some(stats(&run_of(S, 20, 10 * MS, |h, _| {
                        let p = if h == "HDMI-A-2" {
                            "composited"
                        } else {
                            "scanout"
                        };
                        format!("primary={p} overlays=0/1 cursor=plane")
                    }))),
                    ..files.clone()
                },
            ),
            (
                "no columns",
                RunFiles {
                    stats: Some(stats(&run_of(S, 20, 10 * MS, |_, _| String::new()))),
                    ..files.clone()
                },
            ),
            (
                "no frames asked",
                RunFiles {
                    kokectl_log: Some(String::new()),
                    ..files.clone()
                },
            ),
        ] {
            assert!(!Report::of(&broken).unwrap().passed(), "{why}");
        }
    }

    /// s9-check (7.2): the cursor on its plane on every head, and DP-2's VRR on demand alone
    /// in `kokectl output status`.
    #[test]
    fn s9_check_needs_the_cursor_plane_on_every_head() {
        let status = "HDMI-A-2 1920x1080@60 scale 1\n  vrr: none (not capable)\n\
                      DP-2 3840x2160@144 scale 1.5\n  vrr: on-demand (range 48-160 Hz from EDID)\n\
                      DP-4 1920x1080@60 scale 1\n  vrr: none (not capable)\n";
        let log = kokectl(&[
            (5 * S, "output status", status),
            (5 * S, "debug frames", FRAMES),
        ]);
        let frames = run_of(S, 10, 10 * MS, |_, _| PLAIN.to_owned());
        let files = s9("s9-check", &frames, "", &log);
        let report = Report::of(&files).unwrap();
        assert!(report.passed(), "{report}");
        assert!(passed(&report, "kokectl output status: DP-2 vrr on-demand"));
        let dp4_composited = run_of(S, 10, 10 * MS, |head, _| {
            if head == "DP-4" {
                "primary=composited cursor=composited:Transform".to_owned()
            } else {
                PLAIN.to_owned()
            }
        });
        let report = Report::of(&s9("s9-check", &dp4_composited, "", &log)).unwrap();
        assert_eq!(line(&report, "DP-4: the cursor on its plane").0, "FAIL");
        let everywhere = status.replace("none (not capable)", "on-demand (range 48-160 Hz)");
        let report = Report::of(&s9(
            "s9-check",
            &frames,
            "",
            &kokectl(&[(5 * S, "output status", everywhere.as_str())]),
        ))
        .unwrap();
        assert_eq!(line(&report, "kokectl output status").0, "FAIL", "{report}");
    }

    /// s9-capture's helper (m5a-s9 2): grim captures DP-2 20 times, a shot every 200 ms here
    /// (a second in the run), each marked from its start to its end; the shot's frame of DP-2
    /// lies 20–30 ms into it, and DP-2 scans out before, between and after the shots.
    const SHOT_EVERY: u64 = 200 * MS;

    /// The marks of a capture `name` from `from` with `results` for its shots (`ok` or
    /// `failed`), and its end.
    fn capture_marks(name: &str, from: u64, results: &[&str]) -> String {
        let mut marks = mark(from, &format!("{name} start"));
        for (i, result) in results.iter().enumerate() {
            let shot = from + i as u64 * SHOT_EVERY;
            marks += &mark(shot, &format!("{name}-shot start"));
            marks += &mark(
                shot + 50 * MS,
                &format!("{name}-shot end {result} {}", i + 1),
            );
        }
        let ok = results.iter().filter(|r| **r == "ok").count();
        marks += &mark(
            from + 20 * SHOT_EVERY,
            &format!("{name} end captures={ok} sha256=ab"),
        );
        marks
    }

    /// The plain capture from 2 s, the one with the cursor from 7 s.
    const CAPTURE_FROM: u64 = 2 * S;
    const CAPTURE_CURSOR_FROM: u64 = 7 * S;

    /// Whether `t` lies in the frame of a shot of the capture from `from` (20–30 ms into it).
    fn on_a_shot(from: u64, t: u64) -> bool {
        t >= from
            && t < from + 20 * SHOT_EVERY
            && (20 * MS..30 * MS).contains(&((t - from) % SHOT_EVERY))
    }

    /// s9-capture (7.2): each shot of grim rides a composited frame of DP-2 (with the cursor
    /// composited for EmbeddedCapture when it is captured too); between the shots DP-2 scans
    /// out again, as no capture session is left; every shot succeeded; DP-2 is back after.
    #[test]
    fn s9_capture_stops_scanout_for_the_capture_and_resumes_after() {
        let all_ok = ["ok"; 20];
        let marks = capture_marks("capture", CAPTURE_FROM, &all_ok)
            + &capture_marks("capture-cursor", CAPTURE_CURSOR_FROM, &all_ok);
        let good = |head: &str, t: u64| {
            if head != "DP-2" {
                return "primary=composited cursor=plane".to_owned();
            }
            if on_a_shot(CAPTURE_FROM, t) {
                "primary=composited cursor=plane".to_owned()
            } else if on_a_shot(CAPTURE_CURSOR_FROM, t) {
                "primary=composited cursor=composited:EmbeddedCapture".to_owned()
            } else {
                "primary=scanout cursor=plane".to_owned()
            }
        };
        let frames = |columns: &dyn Fn(&str, u64) -> String| run_of(S, 1_200, 10 * MS, columns);
        let log = kokectl(&[(12 * S, "debug frames", FRAMES)]);
        let report = Report::of(&s9("s9-capture", &frames(&good), &marks, &log)).unwrap();
        assert!(report.passed(), "{report}");
        assert!(passed(
            &report,
            "capture: grim's shots that succeeded 20 of 20"
        ));
        assert!(passed(
            &report,
            "capture-cursor: each shot on a composited frame of DP-2"
        ));
        assert!(
            report
                .to_string()
                .contains("capture-cursor: captures=20 sha256=ab")
        );

        // A shot that rode a scanned-out frame.
        let scanned = |head: &str, t: u64| {
            if head == "DP-2"
                && (CAPTURE_FROM + 5 * SHOT_EVERY..CAPTURE_FROM + 6 * SHOT_EVERY).contains(&t)
            {
                "primary=scanout cursor=plane".to_owned()
            } else {
                good(head, t)
            }
        };
        let report = Report::of(&s9("s9-capture", &frames(&scanned), &marks, &log)).unwrap();
        let (verdict, text) = line(&report, "capture: each shot on a composited frame of DP-2");
        assert_eq!(verdict, "FAIL", "{report}");
        assert!(text.contains("19 of 20 shots"), "{text}");

        // The cursor's shots with the cursor on its plane.
        let plane_cursor =
            |head: &str, t: u64| good(head, t).replace("composited:EmbeddedCapture", "plane");
        let report = Report::of(&s9("s9-capture", &frames(&plane_cursor), &marks, &log)).unwrap();
        assert_eq!(
            line(
                &report,
                "capture-cursor: each shot on a composited frame of DP-2"
            )
            .0,
            "FAIL"
        );

        // grim failed every time (and once): its shots are not enough.
        for (results, ok) in [
            (["failed"; 20], 0),
            (
                {
                    let mut r = ["ok"; 20];
                    r[7] = "failed";
                    r
                },
                19,
            ),
        ] {
            let marks = capture_marks("capture", CAPTURE_FROM, &results)
                + &capture_marks("capture-cursor", CAPTURE_CURSOR_FROM, &all_ok);
            let report = Report::of(&s9("s9-capture", &frames(&good), &marks, &log)).unwrap();
            let (verdict, text) = line(&report, "capture: grim's shots that succeeded");
            assert_eq!(verdict, "FAIL", "{report}");
            assert!(text.contains(&format!("{ok} of 20")), "{text}");
        }

        // An older helper's marks without the shots.
        let unshot = mark(CAPTURE_FROM, "capture start")
            + &mark(CAPTURE_FROM + 4 * S, "capture end captures=20 sha256=ab")
            + &capture_marks("capture-cursor", CAPTURE_CURSOR_FROM, &all_ok);
        let report = Report::of(&s9("s9-capture", &frames(&good), &unshot, &log)).unwrap();
        assert_eq!(
            line(&report, "capture: grim's shots that succeeded").0,
            "FAIL"
        );

        // DP-2 not back after the captures.
        let stuck = |head: &str, t: u64| {
            if t >= CAPTURE_FROM {
                good(head, t).replace("primary=scanout", "primary=composited")
            } else {
                good(head, t)
            }
        };
        let report = Report::of(&s9("s9-capture", &frames(&stuck), &marks, &log)).unwrap();
        assert_eq!(line(&report, "DP-2 back after capture-cursor").0, "FAIL");
    }

    /// s9-effects (7.2): DP-2 scanned out, stopped for the effects, and scanned out again.
    #[test]
    fn s9_effects_needs_scanout_back_after_the_effect() {
        let log = kokectl(&[(5 * S, "debug frames", FRAMES)]);
        let with = |back: bool| {
            run_of(S, 30, 100 * MS, move |head, t| {
                let effect = t >= 2 * S && (!back || t < 3 * S);
                let p = if head == "DP-2" && !effect {
                    "scanout"
                } else {
                    "composited"
                };
                format!("primary={p} cursor=plane")
            })
        };
        let report = Report::of(&s9("s9-effects", &with(true), "", &log)).unwrap();
        assert!(report.passed(), "{report}");
        let report = Report::of(&s9("s9-effects", &with(false), "", &log)).unwrap();
        let (verdict, text) = line(&report, "DP-2 scanned out, stopped");
        assert_eq!(verdict, "FAIL");
        assert!(text.ends_with("not back after it stopped"), "{text}");
    }

    /// s9-vrr (7.3, 2.1 の 6): the flip intervals of DP-2 under VRR while the 60 fps video
    /// plays, 95 % within 16.67 ± 1 ms; none refused; VRR off 500 ± 100 ms after the video.
    #[test]
    fn s9_vrr_needs_95_percent_of_applied_intervals_near_the_content_rate() {
        let marks = mark(2 * S, "video start") + &mark(4 * S, "video end");
        let frames_with = |jitter: u64| {
            let mut frames = run_of(S, 10, 100 * MS, |_, _| PLAIN.to_owned());
            for i in 0..110u64 {
                let wobble = if i % 10 == 0 { jitter } else { 0 };
                let t = 2 * S + i * 16_666_667 + wobble;
                frames.push(frame(
                    "DP-2",
                    t,
                    "primary=scanout cursor=plane vrr=on/on/on/on",
                ));
            }
            frames.extend(run_of(5 * S, 5, 100 * MS, |_, _| PLAIN.to_owned()));
            frames
        };
        let middle = [
            vrr_line(1_900 * MS, "vrr requested output=DP-2 value=on"),
            vrr_line(1_901 * MS, "vrr applied output=DP-2 value=on"),
            vrr_line(4_510 * MS, "vrr applied output=DP-2 value=off"),
        ];
        let log = kokectl(&[(5 * S, "debug frames", FRAMES)]);
        let files = s9_with("s9-vrr", 143_998, &frames_with(0), &marks, &log, &middle);
        let report = Report::of(&files).unwrap();
        assert!(report.passed(), "{report}");
        let (_, table) = line(&report, "vrr DP-2 video");
        assert!(table.contains("within 16.67±1 ms 100.0 %"), "{table}");
        assert!(
            report
                .to_string()
                .contains("vrr DP-2: requested 1, prepared 0, queued 0, applied 2")
        );

        let jittery = s9_with(
            "s9-vrr",
            143_998,
            &frames_with(3 * MS),
            &marks,
            &log,
            &middle,
        );
        assert_eq!(
            line(&Report::of(&jittery).unwrap(), "vrr DP-2 video").0,
            "FAIL"
        );
        let late = [
            middle[0].clone(),
            middle[1].clone(),
            vrr_line(4_800 * MS, "vrr applied output=DP-2 value=off"),
        ];
        let late = s9_with("s9-vrr", 143_998, &frames_with(0), &marks, &log, &late);
        assert_eq!(
            line(&Report::of(&late).unwrap(), "VRR off 500 ± 100 ms").0,
            "FAIL"
        );
        let refused = [
            middle[0].clone(),
            vrr_line(1_901 * MS, "vrr refused output=DP-2 value=on"),
            middle[1].clone(),
            middle[2].clone(),
        ];
        let refused = s9_with("s9-vrr", 143_998, &frames_with(0), &marks, &log, &refused);
        assert_eq!(
            line(&Report::of(&refused).unwrap(), "VRR refused: 1").0,
            "FAIL"
        );
    }

    /// s9-vrr-toggle (7.3): none refused, and VRR off on DP-2 while the screen is locked.
    #[test]
    fn s9_vrr_toggle_needs_vrr_off_while_locked() {
        let marks = mark(2 * S, "lock start") + &mark(4 * S, "lock end");
        let with = |off_while_locked: bool| {
            run_of(S, 40, 100 * MS, move |head, t| {
                let locked = (2 * S + 600 * MS..4 * S).contains(&t);
                let vrr = if head == "DP-2" && !(locked && off_while_locked) {
                    "on/on/on/on"
                } else {
                    "off/off/off/off"
                };
                format!("primary=composited cursor=plane vrr={vrr}")
            })
        };
        let log = kokectl(&[(5 * S, "debug frames", FRAMES)]);
        let report = Report::of(&s9("s9-vrr-toggle", &with(true), &marks, &log)).unwrap();
        assert!(report.passed(), "{report}");
        let report = Report::of(&s9("s9-vrr-toggle", &with(false), &marks, &log)).unwrap();
        assert_eq!(line(&report, "VRR off while locked").0, "FAIL");
    }

    /// s9-vrr-cursor (7.3): a still screen with the cursor moving flips at most at VRR's
    /// lowest rate, 48 Hz × the seconds + 1, and at least that often: no wait between the
    /// section's start, its flips and its end longer than the lowest rate's period and as much
    /// again (the cursor late, not stuck). Each movement's own wait is V4's to write.
    #[test]
    fn s9_vrr_cursor_needs_at_most_the_low_rate_flips() {
        let marks = mark(2 * S, "still start") + &mark(4 * S, "still end");
        let with_flips = |flips: &[u64]| {
            let mut frames = run_of(S, 10, 100 * MS, |_, _| PLAIN.to_owned());
            frames.extend(
                flips
                    .iter()
                    .map(|&t| frame("DP-2", t, "cursor=plane vrr=on/on/on/on")),
            );
            frames.extend(run_of(5 * S, 5, 100 * MS, |_, _| PLAIN.to_owned()));
            frames
        };
        let every = |step: u64| {
            (0..2 * S / step)
                .map(|i| 2 * S + i * step)
                .collect::<Vec<_>>()
        };
        let log = kokectl(&[(5 * S, "debug frames", FRAMES)]);
        let report = Report::of(&s9(
            "s9-vrr-cursor",
            &with_flips(&every(1_000_000_000 / 48)),
            &marks,
            &log,
        ))
        .unwrap();
        assert!(report.passed(), "{report}");
        assert!(
            report
                .to_string()
                .contains("per-movement latency not verified (V4)"),
            "{report}"
        );
        let report = Report::of(&s9(
            "s9-vrr-cursor",
            &with_flips(&every(10 * MS)),
            &marks,
            &log,
        ))
        .unwrap();
        let (verdict, text) = line(&report, "DP-2 still for 2.0 s");
        assert_eq!(verdict, "FAIL");
        assert!(
            text.contains("200 flips (at least 1, at most 97)"),
            "{text}"
        );

        // The cursor stuck: no flip at all.
        let report = Report::of(&s9("s9-vrr-cursor", &with_flips(&[]), &marks, &log)).unwrap();
        let (verdict, text) = line(&report, "DP-2 still for 2.0 s");
        assert_eq!(verdict, "FAIL", "{report}");
        assert!(text.contains("0 flips"), "{text}");
        assert_eq!(line(&report, "DP-2 still: the longest wait").0, "FAIL");

        // Stuck for 200 ms in the middle, or before the first flip, or after the last.
        let gap_in_the_middle: Vec<u64> = every(20 * MS)
            .into_iter()
            .filter(|t| !(2_900 * MS..3_100 * MS).contains(t))
            .collect();
        let late_first: Vec<u64> = every(20 * MS)
            .into_iter()
            .filter(|t| *t >= 2_200 * MS)
            .collect();
        let early_last: Vec<u64> = every(20 * MS)
            .into_iter()
            .filter(|t| *t < 3_800 * MS)
            .collect();
        for flips in [gap_in_the_middle, late_first, early_last] {
            let report =
                Report::of(&s9("s9-vrr-cursor", &with_flips(&flips), &marks, &log)).unwrap();
            assert!(passed(&report, "DP-2 still for 2.0 s"), "{report}");
            let (verdict, text) = line(&report, "DP-2 still: the longest wait");
            assert_eq!(verdict, "FAIL", "{report}");
            assert!(text.contains("(at most 41.67 ms)"), "{text}");
        }
    }

    /// An s9-sched run of four sections a setting, each 2.6 s after its 2 s edge with a
    /// frame a millisecond on each head (10,400 a setting), after a slow warm-up; each frame
    /// shown `latency(head, on)` after kokeWM's commit, its client's commit that long before
    /// kokeWM's.
    fn sched_run(latency: impl Fn(&str, bool) -> (u64, Option<u64>)) -> (Vec<Frame>, String) {
        let section = 4_600 * MS;
        let mut marks = mark(0, "sched warm-up");
        let mut frames = Vec::new();
        for head in ["HDMI-A-2", "DP-2", "DP-4"] {
            // The warm-up: slow, and left out.
            for i in 0..500 {
                frames.push(Frame {
                    shown_after: 80 * MS,
                    ..frame(head, S / 2 + i * MS, "")
                });
            }
        }
        for n in 0..8u64 {
            let on = n % 2 == 0;
            let from = 2 * S + n * section;
            marks += &mark(from, if on { "sched on" } else { "sched off" });
            // The section's first 2 s, the plan's switch, slow and left out; then a frame a
            // millisecond.
            let edge = (0..20).map(|i| (from + i * 100 * MS, true));
            let measured = (0..(section - 2 * S) / MS).map(|i| (from + 2 * S + i * MS, false));
            for (t, slow) in edge.chain(measured) {
                for head in ["HDMI-A-2", "DP-2", "DP-4"] {
                    let (shown_after, client_lead) = if slow {
                        (90 * MS, Some(0))
                    } else {
                        latency(head, on)
                    };
                    frames.push(Frame {
                        shown_after,
                        client_lead,
                        ..frame(head, t, "")
                    });
                }
            }
        }
        marks += &mark(2 * S + 8 * section, "sched end");
        frames.sort_by_key(|f| f.t);
        (frames, marks)
    }

    /// s9-sched (2.1 の 8): the halves of each head compared from the clients' commits by
    /// the plan's three verdicts; a 60 Hz head 3 ms faster fails the gain.
    #[test]
    fn s9_sched_compares_the_predictive_halves_by_the_plan() {
        let latency = |dp4_on: u64| {
            move |head: &str, on: bool| {
                let ms = match (head, on) {
                    ("DP-2", true) => 3,
                    ("DP-2", false) => 4,
                    ("DP-4", true) => dp4_on,
                    (_, true) => 3,
                    (_, false) => 9,
                };
                (ms * MS, Some(0))
            }
        };
        let (frames, marks) = sched_run(latency(3));
        let report = Report::of(&s9("s9-sched", &frames, &marks, "")).unwrap();
        assert!(report.passed(), "{report}");
        let text = report.to_string();
        assert!(
            text.contains(
                "  note  scheduler DP-2 predictive=on  (4 x 3 s): commit->shown p50 3.00 p95 3.00 \
                 p99 3.00 ms"
            ),
            "{text}"
        );
        assert!(
            passed(
                &report,
                "the scheduler's A/B (2.1 の 8): DP-4: commit->shown p50 on 3.00 ms, off 9.00 ms"
            ),
            "{text}"
        );

        // DP-4 only 3 ms faster: it fails the 60 Hz heads' gain.
        let (frames, marks) = sched_run(latency(6));
        let report = Report::of(&s9("s9-sched", &frames, &marks, "")).unwrap();
        assert_eq!(
            line(
                &report,
                "the scheduler's A/B (2.1 の 8): DP-4: commit->shown p50"
            )
            .0,
            "FAIL",
            "{report}"
        );
    }

    /// The A/B is judged from the clients' commits (`t_client_commit=`, J-1801), not from
    /// kokeWM's own: a prediction that only delays kokeWM's commit shortens kokeWM's commit to
    /// shown, not the clients'. Without the clients' commits in a setting the head has too few
    /// samples and the row fails.
    #[test]
    fn s9_sched_judges_from_the_clients_commit() {
        // On: kokeWM commits 6 ms later than off, shown 3 ms after it; the clients committed
        // as early as with off, 9 ms before the flip.
        let (frames, marks) = sched_run(|head, on| match (head, on) {
            ("DP-2", _) => (3 * MS, Some(0)),
            (_, true) => (3 * MS, Some(6 * MS)),
            (_, false) => (9 * MS, Some(0)),
        });
        let report = Report::of(&s9("s9-sched", &frames, &marks, "")).unwrap();
        assert!(!report.passed(), "{report}");
        assert_eq!(
            line(
                &report,
                "the scheduler's A/B (2.1 の 8): DP-4: commit->shown p50 on 9.00 ms, off 9.00 ms"
            )
            .0,
            "FAIL",
            "{report}"
        );

        let (frames, marks) = sched_run(|head, on| match (head, on) {
            (_, true) => (3 * MS, None),
            (_, false) => (9 * MS, Some(0)),
        });
        let report = Report::of(&s9("s9-sched", &frames, &marks, "")).unwrap();
        let (verdict, text) = line(
            &report,
            "the scheduler's A/B (2.1 の 8): DP-2: too few samples",
        );
        assert_eq!(verdict, "FAIL", "{report}");
        assert!(text.contains("0 with a client commit (0.0 %)"), "{text}");
        assert_eq!(
            line(
                &report,
                "the scheduler's A/B (2.1 の 8): DP-2: no client commit"
            )
            .0,
            "note",
            "{report}"
        );
    }

    /// A head with fewer than 10,000 flips in a setting has no A/B verdict, and that fails
    /// the row (J-1800: the procedure keeps a client drawing on each head); fewer than four
    /// sections of a setting fail it too. (Too few client commits on the flips: in
    /// `s9_sched_judges_from_the_clients_commit` and `sched_ab`'s tests.)
    #[test]
    fn s9_sched_fails_a_head_short_of_flips() {
        let mut marks = String::new();
        let mut frames = Vec::new();
        for n in 0..8u64 {
            let from = 2 * S + n * 3 * S;
            marks += &mark(from, if n % 2 == 0 { "sched on" } else { "sched off" });
            frames.extend(run_of(from, 20, 50 * MS, |_, _| String::new()));
        }
        marks += &mark(26 * S, "sched end");
        let report = Report::of(&s9("s9-sched", &frames, &marks, "")).unwrap();
        assert!(!report.passed(), "{report}");
        assert_eq!(
            line(
                &report,
                "the scheduler's A/B (2.1 の 8): DP-2: too few samples"
            )
            .0,
            "FAIL",
            "{report}"
        );
        let cut: String = marks.lines().take(3).map(|l| format!("{l}\n")).collect();
        let report = Report::of(&s9("s9-sched", &frames, &cut, "")).unwrap();
        assert_eq!(line(&report, "the A/B's sections").0, "FAIL");
    }

    /// s9-holds and s9-edges (7.2, 7.4): the census of the holds at the end as at the start;
    /// s9-edges also no scanout while locked or powered off, all three back after, VRR wanted
    /// on DP-2 alone, and kokectl's DP-4 in place of its cable noted as an untried hotplug.
    #[test]
    fn s9_edges_and_holds_need_the_holds_back() {
        let held = CENSUS.replace("app.scanout_holds 0 0", "app.scanout_holds 1 0");
        let log = |end: &str| {
            kokectl(&[
                (S, "debug census", CENSUS),
                (5 * S, "debug frames", FRAMES),
                (9 * S, "debug census", end),
            ])
        };
        let holds = run_of(S, 10, 100 * MS, |head, _| {
            let p = if head == "DP-2" {
                "scanout"
            } else {
                "composited"
            };
            format!("primary={p} cursor=plane")
        });
        assert!(
            Report::of(&s9("s9-holds", &holds, "", &log(CENSUS)))
                .unwrap()
                .passed()
        );
        let report = Report::of(&s9("s9-holds", &holds, "", &log(&held))).unwrap();
        let (verdict, _) = line(&report, "the census of the holds as at the start");
        assert_eq!(verdict, "FAIL", "{report}");
        assert!(
            report.to_string().contains("app.scanout_holds 0 -> 1"),
            "{report}"
        );

        let marks = mark(2 * S, "lock start")
            + &mark(3 * S, "lock end")
            + &mark(4 * S, "dpms start")
            + &mark(5 * S, "dpms end")
            + &mark(6 * S, "output-off start")
            + &mark(7 * S, "output-off end");
        let edges = |scan_while_locked: bool| {
            run_of(S, 80, 100 * MS, move |head, t| {
                let quiet = (2 * S..3 * S).contains(&t) || (4 * S..5 * S).contains(&t);
                let p = if head == "DP-2" && (!quiet || scan_while_locked) {
                    "scanout"
                } else {
                    "composited"
                };
                let vrr = if head == "DP-2" {
                    "on/on/on/on"
                } else {
                    "off/off/off/off"
                };
                format!("primary={p} cursor=plane vrr={vrr}")
            })
        };
        let report = Report::of(&s9("s9-edges", &edges(false), &marks, &log(CENSUS))).unwrap();
        assert!(
            passed(&report, "no scanout while locked or powered off"),
            "{report}"
        );
        assert!(passed(&report, "DP-2 back after the edges"), "{report}");
        assert!(passed(&report, "VRR wanted on DP-2 alone"), "{report}");
        assert!(
            report.to_string().contains("hotplug is untried"),
            "{report}"
        );
        let report = Report::of(&s9("s9-edges", &edges(true), &marks, &log(CENSUS))).unwrap();
        assert_eq!(line(&report, "no scanout while locked").0, "FAIL");
    }

    /// s9-lost (7.4): each head's first frame after each rebuild composited, then DP-2's
    /// planes and VRR back.
    #[test]
    fn s9_lost_needs_a_composited_first_frame_after_each_rebuild() {
        let rebuilt = format!(
            "{}  INFO kokewm_core::app::recovery: gpu recovered n=1 epoch=1 timeline_from=1 \
             outcome=idle devices=1",
            at(3 * S)
        );
        let with = |scanout_first: bool| {
            run_of(S, 40, 100 * MS, move |head, t| {
                let first = (3 * S..3 * S + 100 * MS).contains(&t);
                let p = if head == "DP-2" && (!first || scanout_first) {
                    "scanout"
                } else {
                    "composited"
                };
                format!("primary={p} cursor=plane vrr=on/on/on/on")
            })
        };
        let log = kokectl(&[(5 * S, "debug frames", FRAMES)]);
        let report = Report::of(&s9_with(
            "s9-lost",
            143_998,
            &with(false),
            "",
            &log,
            std::slice::from_ref(&rebuilt),
        ))
        .unwrap();
        assert!(
            passed(
                &report,
                "each head's first frame after each of 1 rebuilds composited"
            ),
            "{report}"
        );
        assert!(
            passed(&report, "DP-2 back after the last rebuild"),
            "{report}"
        );
        let report = Report::of(&s9_with(
            "s9-lost",
            143_998,
            &with(true),
            "",
            &log,
            std::slice::from_ref(&rebuilt),
        ))
        .unwrap();
        assert_eq!(line(&report, "each head's first frame").0, "FAIL");
    }

    /// s9-config (7.4, 4.8): each configuration's TEST before any modeset of the section.
    #[test]
    fn s9_config_needs_the_test_before_any_modeset() {
        let marks = mark(2 * S, "config start") + &mark(4 * S, "config end");
        let test = |ns: u64| {
            format!(
                "{}  INFO kokewm_core::app::tty::outputs: config test result=passed \
                 modeset_after=true",
                at(ns)
            )
        };
        let report = Report::of(&s9_with(
            "s9-config",
            143_998,
            &run_of(S, 30, 100 * MS, |_, _| PLAIN.to_owned()),
            &marks,
            "",
            &[test(2_500 * MS)],
        ))
        .unwrap();
        assert!(
            passed(&report, "the configuration tests (4.8): 1 logged"),
            "{report}"
        );
        assert!(report.to_string().contains("KMS refused no configuration"));
        let report = Report::of(&s9_with(
            "s9-config",
            143_998,
            &run_of(S, 30, 100 * MS, |_, _| PLAIN.to_owned()),
            &marks,
            "",
            &[],
        ))
        .unwrap();
        assert_eq!(line(&report, "the configuration tests (4.8)").0, "FAIL");
    }

    /// cp-m5a-2-review B4-6: each section of s9-config needs its own TEST, before any
    /// modeset of that section: a second section without one fails, and so does a modeset
    /// in it before its TEST that comes after the first section's.
    #[test]
    fn s9_config_needs_a_test_in_each_section_before_its_modesets() {
        let marks = mark(2 * S, "config start")
            + &mark(3 * S, "config end")
            + &mark(4 * S, "config start")
            + &mark(5 * S, "config end");
        let test = |ns: u64| {
            format!(
                "{}  INFO kokewm_core::app::tty::outputs: config test result=passed \
                 modeset_after=true",
                at(ns)
            )
        };
        let modeset_at = |at: u64| {
            run_of(S, 60, 100 * MS, move |head, t| {
                if head == "DP-2" && t == at {
                    format!("modeset=1 {PLAIN}")
                } else {
                    PLAIN.to_owned()
                }
            })
        };
        let config = |frames: &[Frame], tests: &[String]| {
            Report::of(&s9_with("s9-config", 143_998, frames, &marks, "", tests)).unwrap()
        };

        let report = config(
            &modeset_at(4_200 * MS),
            &[test(2_500 * MS), test(4_100 * MS)],
        );
        assert!(
            passed(&report, "the configuration tests (4.8): 2 logged"),
            "{report}"
        );
        let report = config(&modeset_at(4_200 * MS), &[test(2_500 * MS)]);
        assert_eq!(
            line(&report, "the configuration tests (4.8)").0,
            "FAIL",
            "the second section has no TEST: {report}"
        );
        let report = config(
            &modeset_at(4_200 * MS),
            &[test(2_500 * MS), test(4_600 * MS)],
        );
        assert_eq!(
            line(&report, "the configuration tests (4.8)").0,
            "FAIL",
            "a modeset of the second section before its TEST: {report}"
        );
    }

    /// s9-hdr (7.4): while DP-2 shows HDR no scanout and the cursor composited for
    /// HdrOutput; both back after; a still section within holds the lowest rate's flips.
    #[test]
    fn s9_hdr_needs_no_scanout_and_the_cursor_composited_in_hdr() {
        let marks = mark(2 * S, "hdr start") + &mark(4 * S, "hdr end");
        let with = |plane_in_hdr: bool| {
            run_of(S, 40, 100 * MS, move |head, t| {
                let hdr = (2 * S..4 * S).contains(&t) && head == "DP-2";
                let p = if head == "DP-2" && !hdr {
                    "scanout"
                } else {
                    "composited"
                };
                let c = if hdr && !plane_in_hdr {
                    "composited:HdrOutput"
                } else {
                    "plane"
                };
                format!("primary={p} cursor={c}")
            })
        };
        let log = kokectl(&[
            (2 * S, "output DP-2 hdr on", ""),
            (4 * S, "output DP-2 hdr off", ""),
            (5 * S, "debug frames", FRAMES),
        ]);
        let report =
            Report::of(&s9_with("s9-hdr", 60_000, &with(false), &marks, &log, &[])).unwrap();
        assert!(passed(&report, "DP-2 in HDR: no scanout (0)"), "{report}");
        assert!(passed(&report, "DP-2 back after HDR"), "{report}");
        let report =
            Report::of(&s9_with("s9-hdr", 60_000, &with(true), &marks, &log, &[])).unwrap();
        assert_eq!(line(&report, "DP-2 in HDR").0, "FAIL");
    }

    /// s9-hygiene (7.2): the census taken and the desktop's fingerprint as at the session's
    /// start; what changed is named.
    #[test]
    fn s9_hygiene_needs_the_desktop_as_at_the_start() {
        let frames = run_of(S, 10, 100 * MS, |_, _| PLAIN.to_owned());
        let log = kokectl(&[(5 * S, "debug census", CENSUS)]);
        let with = |print: &str| RunFiles {
            s9: S9Files {
                fingerprint: Some(print.to_owned()),
                ..S9Files::default()
            },
            ..s9("s9-hygiene", &frames, "", &log)
        };
        let report = Report::of(&with("unchanged\n")).unwrap();
        assert!(report.passed(), "{report}");
        let report = Report::of(&with("changed (exit 1)\n+ process Xwayland 4242\n")).unwrap();
        let (verdict, text) = line(&report, "the desktop's fingerprint");
        assert_eq!(verdict, "FAIL");
        assert!(text.ends_with("changed (exit 1)"), "{text}");
        assert!(report.to_string().contains("process Xwayland 4242"));
    }

    /// The K0 probe's pass lines as its summary writes them (the probe's `report.rs`:
    /// `K0 pass line: {PASS|NOT PASSED} (seat {:?}, no call while paused {:?}, resumed {:?},
    /// restored {:?}, nothing left {:?})`, each a verdict `Pass`, `Fail` or `NotExercised`).
    const K0_PASSED: &str = "K0 pass line: PASS (seat Pass, no call while paused Pass, resumed \
                             Pass, restored Pass, nothing left Pass)";
    const K0_NOT_PASSED: &str = "K0 pass line: NOT PASSED (seat Pass, no call while paused \
                                 NotExercised, resumed NotExercised, restored Fail, nothing \
                                 left Pass)";

    /// S9a (7.1): drm_info's dump is JSON of the devices; the probe ran is the one recorded,
    /// ended with 0 and its pass line says PASS, with its record.
    #[test]
    fn the_s9a_runs_are_held_to_their_dump_and_the_probes_pass_line() {
        let base = |run: &str| RunFiles {
            kokewm_log: None,
            stats: None,
            ..m2(run, 143_998, 0)
        };
        let info = |dump: &str| RunFiles {
            s9: S9Files {
                drm_info: Some(dump.to_owned()),
                ..S9Files::default()
            },
            ..base("s9a-info")
        };
        let report = Report::of(&info("{\"/dev/dri/card1\": {}}")).unwrap();
        assert!(report.passed(), "{report}");
        assert!(passed(&report, "drm_info.json: 1 devices"));
        assert!(!Report::of(&info("")).unwrap().passed());
        assert!(!Report::of(&info("{")).unwrap().passed());

        let probe = |summary: &str, recorded: &str| RunFiles {
            run_artifacts: Some(format!(
                "build: {BUILD}\nprobe sha256: {SHA}\nprobe recorded sha256: {recorded}\n"
            )),
            s9: S9Files {
                k0_summary: Some(summary.to_owned()),
                k0_json: true,
                ..S9Files::default()
            },
            ..base("s9a-probe")
        };
        let summary = |pass_line: &str| format!("end: done\nrestore: ok\n{pass_line}\n");
        let report = Report::of(&probe(&summary(K0_PASSED), SHA)).unwrap();
        assert!(report.passed(), "{report}");
        let report = Report::of(&probe(&summary(K0_NOT_PASSED), SHA)).unwrap();
        assert_eq!(line(&report, "the K0 probe's pass line").0, "FAIL");
        let other = "0".repeat(64);
        let report = Report::of(&probe(&summary(K0_PASSED), &other)).unwrap();
        assert_eq!(line(&report, "artifacts (m5a-plan 7.1)").0, "FAIL");
    }

    /// m5a-plan 7.0 and 7.6: S9 passes only when each of its rows passed on the last build;
    /// a row passed on another build does not count, and a failed row on the last build
    /// fails it however it did before.
    #[test]
    fn a_row_passed_on_another_build_id_does_not_count() {
        let old = Some("aaaaaaaaaaaa-0-0");
        let new = Some("bbbbbbbbbbbb-0-0");
        let rows = super::S9_ROWS;
        let mut runs: Vec<(&str, Option<&str>, bool)> =
            rows.iter().map(|&r| (r, old, true)).collect();
        let (text, ok) = session_summary(&runs);
        assert!(ok, "{text}");
        assert!(
            text.ends_with("S9: PASS on build aaaaaaaaaaaa-0-0\n"),
            "{text}"
        );
        // A fix: the new build runs its check and two rows again.
        runs.extend([
            ("s9-check", new, true),
            ("s9-scanout", new, true),
            ("s9-holds", new, false),
        ]);
        let (text, ok) = session_summary(&runs);
        assert!(!ok, "{text}");
        assert!(
            text.contains("  s9-cursor      not run on this build (passed on aaaaaaaaaaaa-0-0: does not count)"),
            "{text}"
        );
        assert!(text.contains("  s9-holds       FAIL"), "{text}");
        assert!(text.contains("  s9-scanout     PASS"), "{text}");
        runs.extend(rows.iter().map(|&r| (r, new, true)));
        let (text, ok) = session_summary(&runs);
        assert!(ok, "{text}");
        assert!(!session_summary(&[("s9-use", None, true)]).1);
        assert_eq!(rows.len(), 17);
    }

    /// m5a-s9 3.3: the plane columns as the stats write them; a malformed one is an error
    /// naming its line, and a line without them has none.
    #[test]
    fn the_plane_columns_parse_and_refuse_bad_values() {
        let frames = plane_frames(
            "output=DP-2 seq=1 t_render=10 primary=scanout overlays=1/2 \
             cursor=not-taken:claim vrr=on/on/off/off wakeups=0\n\
             output=DP-4 seq=1 t_render=20 t_frame_done=30 cursor=composited:HdrOutput\n\
             output=HDMI-A-2 seq=1 t_render=20\n",
        )
        .unwrap();
        assert_eq!(frames.len(), 3);
        assert!(frames[0].scanout() && !frames[0].applied());
        assert_eq!(frames[0].overlays, Some((1, 2)));
        assert_eq!(
            frames[0].cursor,
            Some(super::CursorPlane::NotTaken("claim".to_owned()))
        );
        assert_eq!(frames[1].shown, Some(30));
        assert!(!frames[2].has_columns());
        for bad in [
            "t_render=1 primary=overlay",
            "t_render=1 overlays=1",
            "t_render=1 cursor=composited:",
            "t_render=1 vrr=on/on",
            "t_render=1 vrr=on/on/yes/off",
            "primary=scanout",
        ] {
            let e = plane_frames(bad).unwrap_err();
            assert!(e.starts_with("line 1: bad "), "{bad}: {e}");
        }
    }
}
