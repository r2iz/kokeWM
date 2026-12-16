// SPDX-License-Identifier: GPL-3.0-or-later
//! What S10's runs check beyond a session's (m5b-plan 7.0–7.3; docs/design/m5b-s10.md 1.4,
//! 1.5, 2). The first line of an S10 report is what the run ran (7.0): S9's line (the build
//! with its commit, kokewm's and kokectl's sha256, the configuration's, the staged host's build,
//! Smithay's rev and kokeWM's patch) with the staged policy host's sha256, the held packages'
//! and the test patterns' manifest's (`artifacts.txt`). Then each row's numbers (the "数"
//! column of m5b-plan 7.1–7.3) as kokeWM's records give them: each head's planes (the stats'
//! plane columns; DP-2 in HDR never scans out and composites the cursor for `HdrOutput`), the
//! description DP-2 is told by (`kokectl output DP-2 color`), the steps the run's helper
//! marked, the decoder mpv took (its log), drm.debug's DP links and the four facts of s10-144
//! apart (PR-26), the surfaces' color (`kokectl debug surfaces`, which the helper asks while
//! mpv plays) and the capture's tone mapped frames (the `capture session ended` line's
//! `hdr_tonemapped_frames`). A number a run does not evidence fails its row. What the user saw
//! is the user's form (the "目視" column, m4-plan 7.0's four grades); absolute luminance is
//! not verified (no calibrator: m5b-s10 1.5). The rows of several runs come together in
//! [`session_summary`] (7.6: one build's rows only).

use super::clock::RunClock;
use super::color;
use super::device_loss::{GPU_LOST, GPU_RECOVERED};
use super::drm_debug::link_computations;
use super::kokectl_log::{self, KokectlCommand};
use super::kokewm_log::{LogEvent, utc_micros};
use super::run_dir::RunFiles;
use super::s9::{self, HeadPlanes, PlaneFrame, S9Artifacts, is_hex, plane_frames};
use super::{KOKEWM_CORE, Report};

/// The rows of m5b-plan 7.1–7.3 a run is, by what the report checks of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum S10Row {
    /// s10-check: DP-2 told PQ on BT.2020 with 203 cd/m² white, its cursor composited for
    /// HDR, the SDR heads' cursor on its plane.
    Check,
    /// s10-sdr: DP-2's cursor composited for HDR, DP-4's on its plane, the four marks of
    /// ADR-009's question (v).
    Sdr,
    /// s10-mpv: the five HDR10 patterns played; mpv's surface told PQ on BT.2020 in RGB10 or
    /// FP16, composited.
    Mpv,
    /// s10-path: the cursor, the capture and the drag marked on a still HDR picture.
    Path,
    /// s10-wsi: the WSI client's RGB10 / PQ and FP16 / scRGB swapchains presented (its logs).
    Wsi,
    /// s10-yuv: NV12 and P010 decoded by VA-API (mpv's logs); mpv's NV12 and P010 surfaces
    /// decoded with their representation, without media compression.
    Yuv,
    /// s10-capture: the plain and the HDR shot taken; their tone mapped frames.
    Capture,
    /// s10-switch: no scanout on DP-2 while it shows HDR (the switches are `HdrSteps`').
    Switch,
    /// s10-lost: the switch's and DPMS's losses marked, the switch's loss in its middle by
    /// kokewm's log, DP-2 composited while the log shows it in HDR (the losses are the
    /// session's `ExpectedLosses::ByHand`, the switch `HdrSteps`').
    Lost,
    /// s10-144: drm.debug held, DP-2's DP link, the 10-bit scanout buffer and max bpc 10.
    Rate144,
    /// s10-144-60: the comparison at 60 Hz played.
    Rate60,
    /// s10-hygiene: S9's (the census, the desktop's fingerprint).
    Hygiene,
    /// s10-game (S10-2, 7.4): the game's surface (not mpv's) told PQ or scRGB, decoded and
    /// composited (`kokectl debug surfaces`).
    Game,
    /// s10-portal: the portal's screen casts ended without a missed frame (the cast's end line);
    /// the path's switches are the user's to see.
    Portal,
    /// s10-chromium: best effort, its surfaces recorded, not judged.
    Chromium,
    /// s10-daily: the session's checks alone (the SDR pictures are the user's).
    Daily,
}

const DP2: &str = "DP-2";
const DP4: &str = "DP-4";
const HDMI: &str = "HDMI-A-2";

/// The patterns s10-mpv plays (m5b-s10 3.1), and s10-yuv's.
const MPV_PATTERNS: [&str; 5] = [
    "pq-steps",
    "bt2020-primaries",
    "gray-ramps",
    "hdr10-motion",
    "hdr10-over-metadata",
];
const YUV_PATTERNS: [&str; 2] = ["sdr-nv12-motion", "hdr10-motion"];

/// What mpv logs once it decodes through VA-API (its `vd` module).
const VAAPI: &str = "Using hardware decoding (vaapi";

/// The WSI client's swapchains s10-wsi runs (m5b-plan 7.1), as the helper's `wsi KIND` asks
/// them: the kind, the format and the color space (Vulkan's names).
const WSI_SWAPCHAINS: [(&str, &str, &str); 2] = [
    ("hdr10", "A2B10G10R10_UNORM_PACK32", "HDR10_ST2084_EXT"),
    ("scrgb", "R16G16B16A16_SFLOAT", "EXTENDED_SRGB_LINEAR_EXT"),
];
/// The frames the helper's `wsi` asks the WSI client to present (`--frames`).
const WSI_FRAMES: u64 = 1800;

/// The scanout buffers of 10 bits per channel, as kokewm's `scanout buffer` line names them.
const TEN_BIT: [&str; 4] = ["XR30", "AR30", "XB30", "AB30"];
/// The client buffers of an HDR swapchain (m5b-plan 7.1 s10-mpv): RGB10 or FP16.
const HDR_BUFFERS: [&str; 6] = ["XR30", "AR30", "XB30", "AB30", "XB4H", "AB4H"];

/// One line of `kokectl debug surfaces` (kokectl's `surface_line`): `TOPLEVEL APP_ID ROLE:
/// format F modifier M; DESCRIPTION; alpha A coefficients C range R chroma L; decoded|as-is;
/// scanout S`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SurfaceLine<'a> {
    app_id: &'a str,
    format: &'a str,
    modifier: &'a str,
    /// `untagged`, or `tf TF primaries P luminance ...`.
    description: &'a str,
    coefficients: &'a str,
    decoded: bool,
    scanout: &'a str,
    line: &'a str,
}

impl<'a> SurfaceLine<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let (head, rest) = line.split_once(": ")?;
        let mut parts = rest.split("; ");
        let buffer = parts.next()?;
        let description = parts.next()?;
        let representation = parts.next()?;
        let decoded = parts.next()?;
        let scanout = parts.next()?.strip_prefix("scanout ")?;
        let word_after = |text: &'a str, key: &str| {
            let mut words = text.split(' ');
            words.find(|w| *w == key)?;
            words.next()
        };
        Some(Self {
            app_id: head.split(' ').nth(1)?,
            format: word_after(buffer, "format")?,
            modifier: word_after(buffer, "modifier")?,
            description,
            coefficients: word_after(representation, "coefficients")?,
            decoded: decoded == "decoded",
            scanout,
            line,
        })
    }
}

/// What an S10 run ran, as its `artifacts.txt` records it (m5b-s10 1.4).
struct S10Artifacts<'a> {
    s9: S9Artifacts<'a>,
    policy: &'a str,
    packages: &'a str,
    patterns: &'a str,
}

impl<'a> S10Artifacts<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        Ok(Self {
            s9: S9Artifacts::parse(text)?,
            policy: s9::field(text, "policy sha256")?,
            packages: s9::field(text, "packages sha256")?,
            patterns: s9::field(text, "patterns sha256")?,
        })
    }
}

/// The rows S10 needs passed on one build (m5b-plan 7.1–7.4, 7.6): S10-1a's, S10-1b's,
/// S10-1c's and S10-2's.
const S10_ROWS: [&str; 16] = [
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
];

/// The summary of S10 over `runs` in the order they ran, as S9's (m5b-plan 7.0, 7.6): only
/// the rows of the last build count. Its text and whether every row passed on that build.
pub(crate) fn session_summary(runs: &[(&str, Option<&str>, bool)]) -> (String, bool) {
    s9::rows_summary("S10", "m5b-plan 7.6", "s10-", &S10_ROWS, runs)
}

/// The UTC time (µs) of each mark of `marks.log` with its words, in order.
fn marks_utc(text: &str) -> Vec<(i64, &str)> {
    text.lines()
        .filter_map(|l| {
            let (time, mark) = l.split_once(' ')?;
            Some((utc_micros(time)?, mark))
        })
        .collect()
}

/// The periods s10-switch's helper marked DP-2 in HDR (CLOCK_MONOTONIC, ns, through the run's
/// `clock`): from `hdr on start` to the next `hdr off end`, and from `hdr toggle start` (from
/// SDR) to the run's end.
fn hdr_periods(marks: &str, clock: RunClock) -> Vec<(i128, Option<i128>)> {
    let mut periods: Vec<(i128, Option<i128>)> = Vec::new();
    for (micros, mark) in marks_utc(marks) {
        let t = clock.monotonic_ns_of_micros(micros);
        if mark == "hdr on start" || mark == "hdr toggle start" {
            periods.push((t, None));
        } else if mark.starts_with("hdr off end")
            && let Some(open) = periods.last_mut().filter(|p| p.1.is_none())
        {
            open.1 = Some(t);
        }
    }
    periods
}

/// The periods kokewm's log shows DP-2 in HDR in a run that starts in HDR (CLOCK_MONOTONIC,
/// ns, through the run's `clock`): from the start to the first switch's start, and from the
/// end of each switch that left it in HDR (`shows="hdr"`: rolled back, or to HDR) to the next
/// switch's start. While a switch goes on DP-2 is in neither.
fn logged_hdr_periods(events: &[LogEvent<'_>], clock: RunClock) -> Vec<(i128, Option<i128>)> {
    let mut periods: Vec<(i128, Option<i128>)> = vec![(i128::MIN, None)];
    for event in events.iter().filter(|e| e.logged_in(color::HDR)) {
        let Some(t) = clock.monotonic_ns(event) else {
            continue;
        };
        if event.says(color::SWITCH_STARTED) {
            if let Some(open) = periods.last_mut().filter(|p| p.1.is_none()) {
                open.1 = Some(t);
            }
        } else if event.says(color::SWITCH_DONE) && event.field("shows") == Some("\"hdr\"") {
            periods.push((t, None));
        }
    }
    periods
}

impl Report {
    /// The artifacts of an S10 run (m5b-plan 7.0; m5b-s10 1.4), its report's first line.
    pub(super) fn check_s10_artifacts(&mut self, files: &RunFiles) {
        let text = "artifacts (m5b-plan 7.0): ";
        let Some(record) = &files.run_artifacts else {
            return self.require(false, format!("{text}no artifacts.txt"));
        };
        let record = match S10Artifacts::parse(record) {
            Ok(record) => record,
            Err(e) => return self.require(false, format!("{text}{e}")),
        };
        let (mut line, mut problems) = s9::artifacts_line(&record.s9, files);
        for (what, sha) in [
            ("the staged policy host", record.policy),
            ("the held packages", record.packages),
            ("the test patterns' manifest", record.patterns),
        ] {
            if !is_hex(sha, &[64]) {
                problems.push(format!("{what}'s sha256 is not one"));
            }
        }
        line = line.replacen("artifacts (m5a-plan 7.0): ", text, 1);
        line += &format!(
            " policy={} packages={} patterns={}",
            record.policy, record.packages, record.patterns
        );
        if !problems.is_empty() {
            line += &format!("; {}", problems.join("; "));
        }
        self.require(problems.is_empty(), line);
    }

    /// The checks of the S10 row `row` (m5b-plan 7.1–7.3; m5b-s10 2): from kokewm's `events`,
    /// the run's files and the run's `heads` in order. Every row gives each head's plane
    /// result summary.
    pub(super) fn check_s10_row(
        &mut self,
        row: S10Row,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        heads: &[&str],
    ) {
        if row == S10Row::Hygiene {
            return self.check_s9_row(s9::S9Row::Hygiene, events, files, heads);
        }
        let frames = match plane_frames(files.stats.as_deref().unwrap_or("")) {
            Ok(frames) => frames,
            Err(e) => return self.require(false, format!("the plane columns: {e}")),
        };
        let of = |head: &str| -> Vec<&PlaneFrame> {
            frames.iter().filter(|f| f.head() == head).collect()
        };
        let planes = |head: &str| HeadPlanes::of(of(head));
        for &head in heads {
            self.note(planes(head).line(head));
        }
        self.require(
            frames.iter().any(PlaneFrame::has_columns),
            "the plane columns of the stats (m5a-s9 3.3)".to_owned(),
        );
        let commands = files
            .kokectl_log
            .as_deref()
            .map(kokectl_log::commands)
            .unwrap_or_default();
        let marks_text = files.s9.marks.as_deref().unwrap_or("");
        let marked = |mark: &str| marks_utc(marks_text).iter().any(|(_, m)| *m == mark);
        let dp2_within = |periods: &[(i128, Option<i128>)]| -> Vec<&PlaneFrame> {
            of(DP2)
                .into_iter()
                .filter(|f| {
                    let t = i128::from(f.t_render());
                    periods
                        .iter()
                        .any(|&(from, to)| t >= from && to.is_none_or(|to| t < to))
                })
                .collect()
        };
        if row != S10Row::Switch && row != S10Row::Lost {
            self.check_dp2_in_hdr(&of(DP2), "the whole run");
        }
        match row {
            S10Row::Check => {
                self.check_output_color(&commands);
                for head in [HDMI, DP4] {
                    let p = planes(head);
                    self.require(
                        p.cursor_plane > 0,
                        format!(
                            "{head} (SDR): the cursor on its plane ({} frames)",
                            p.cursor_plane
                        ),
                    );
                }
            }
            S10Row::Sdr => {
                let p = planes(DP4);
                self.require(
                    p.cursor_plane > 0,
                    format!(
                        "DP-4 (SDR): the cursor on its plane ({} frames; not taken {})",
                        p.cursor_plane,
                        p.not_taken()
                    ),
                );
                let missing: Vec<&str> = ["v-a", "v-b", "v-c", "v-d"]
                    .into_iter()
                    .filter(|m| !marked(m))
                    .collect();
                self.require(
                    missing.is_empty(),
                    format!(
                        "ADR-009's question (v): the arrow placed at each mark (missing: {})",
                        if missing.is_empty() {
                            "none".to_owned()
                        } else {
                            missing.join(", ")
                        }
                    ),
                );
                self.note(
                    "ADR-009's question (v): (v-a) the edge and (v-b) the white are the user's \
                     answers in the form; the brightness gate is the gate's (gate-<ID>.txt); \
                     the 203 cd/m2 white's absolute luminance is not verified (no calibrator)"
                        .to_owned(),
                );
            }
            S10Row::Mpv => {
                self.check_played("play", &MPV_PATTERNS, marks_text);
                self.check_hdr_surface(&commands);
            }
            S10Row::Path => {
                let missing: Vec<&str> = ["cursor", "capture start", "drag"]
                    .into_iter()
                    .filter(|m| !marked(m))
                    .collect();
                self.require(
                    missing.is_empty(),
                    format!(
                        "the paths marked: the cursor, the capture and the drag (missing: {})",
                        if missing.is_empty() {
                            "none".to_owned()
                        } else {
                            missing.join(", ")
                        }
                    ),
                );
                let captures = marks_utc(marks_text)
                    .iter()
                    .find_map(|(_, m)| m.strip_prefix("capture end captures="))
                    .and_then(|n| n.parse::<u32>().ok());
                self.require(
                    captures == Some(10),
                    format!(
                        "grim's ten captures: {}",
                        captures.map_or("none".to_owned(), |n| n.to_string())
                    ),
                );
                let dp2 = of(DP2);
                let changes = dp2
                    .windows(2)
                    .filter(|w| w[0].cursor_kind() != w[1].cursor_kind())
                    .count();
                self.note(format!(
                    "DP-2's cursor changed its path {changes} times (the brightness at each is the user's)"
                ));
            }
            S10Row::Wsi => {
                for swapchain in WSI_SWAPCHAINS {
                    self.check_wsi(swapchain, marks_text, files);
                }
                self.note(
                    "the description's ready / ready2: not evidenced by a TTY run (no wire \
                     record); e2e's ext_wsi reads Mesa's wire"
                        .to_owned(),
                );
            }
            S10Row::Yuv => {
                self.check_played("yuv", &YUV_PATTERNS, marks_text);
                for name in YUV_PATTERNS {
                    let log = files
                        .s10
                        .mpv_logs
                        .iter()
                        .find(|(file, _)| *file == format!("yuv-{name}.log"))
                        .map(|(_, text)| text.as_str());
                    self.require(
                        log.is_some_and(|l| l.contains(VAAPI)),
                        format!(
                            "{name}: mpv decoded through VA-API (yuv-{name}.log: {})",
                            match log {
                                None => "none",
                                Some(l) if l.contains(VAAPI) => "names it",
                                Some(_) => "does not name it",
                            }
                        ),
                    );
                }
                self.check_yuv_surfaces(&commands);
            }
            S10Row::Capture => self.check_shots(events, marks_text),
            S10Row::Switch => {
                let Ok(clock) = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref())
                else {
                    return self.require(false, "marks.log cannot be placed".to_owned());
                };
                let hdr = hdr_periods(marks_text, clock);
                self.require(
                    !hdr.is_empty(),
                    format!("HDR periods marked: {}", hdr.len()),
                );
                self.check_dp2_in_hdr(&dp2_within(&hdr), "its HDR periods");
            }
            S10Row::Lost => {
                for kind in ["dpms", "switch"] {
                    let found = marks_utc(marks_text).iter().any(|(_, m)| {
                        m.starts_with("lost ") && m.ends_with(&format!(" start {kind}"))
                    });
                    self.require(found, format!("a loss during {kind}: {found}"));
                }
                self.check_loss_during_switch(events);
                match RunClock::of(files.clock.as_deref(), files.end_clock.as_deref()) {
                    Ok(clock) => self.check_dp2_in_hdr(
                        &dp2_within(&logged_hdr_periods(events, clock)),
                        "its HDR periods by kokewm's log",
                    ),
                    Err(e) => self.require(
                        false,
                        format!("DP-2 in HDR: kokewm's log cannot be placed in the stats ({e})"),
                    ),
                }
                if !marked("unplug start") {
                    self.note(
                        "DP-4's cable was not pulled (sh s10.sh unplug): hotplug untried"
                            .to_owned(),
                    );
                }
            }
            S10Row::Rate144 => self.check_rate_144(events, files),
            S10Row::Rate60 => self.check_played("play", &["gray-ramps"], marks_text),
            S10Row::Game => self.check_game_surface(&commands),
            S10Row::Portal => self.check_casts(events),
            S10Row::Chromium => {
                let answers: Vec<&KokectlCommand> = commands
                    .iter()
                    .filter(|c| c.args == "debug surfaces" && c.exit == Some(0))
                    .collect();
                if answers.is_empty() {
                    self.note("Chromium's surfaces: not asked (best effort)".to_owned());
                }
                for answer in answers {
                    self.note_with(
                        format!(
                            "Chromium's surfaces (best effort, not judged) at {}",
                            answer.time
                        ),
                        answer.answer.iter().cloned(),
                    );
                }
            }
            S10Row::Daily | S10Row::Hygiene => {}
        }
    }

    /// DP-2 in HDR over `frames` (ADR-029 decision 27, m5b-plan 2.1 の 12; ADR-009): no client
    /// buffer scanned out, and the cursor never on its plane but composited for `HdrOutput`.
    fn check_dp2_in_hdr(&mut self, frames: &[&PlaneFrame], over: &str) {
        let p = HeadPlanes::of(frames.iter().copied());
        let hdr_cursor = p.cursor_composited_for("HdrOutput");
        self.require(
            p.scanout == 0 && p.overlay_frames == 0 && p.cursor_plane == 0,
            format!(
                "DP-2 in HDR over {over}: no scanout ({}), no overlay ({}), the cursor never on its \
                 plane ({}); composited for HdrOutput in {hdr_cursor} of {} frames showing it",
                p.scanout,
                p.overlay_frames,
                p.cursor_plane,
                p.cursor_shown()
            ),
        );
    }

    /// s10-lost's loss in the middle of the HDR switch (m5b-plan 7.2), by kokewm's log rather
    /// than the helper's timing: a switch that started (`color switch`) before a loss (`gpu
    /// lost`) and ended (`color switch done`: done or rolled back) after its rebuild (`gpu
    /// recovered`).
    fn check_loss_during_switch<'a>(&mut self, events: &[LogEvent<'a>]) {
        type Span<'l> = ((i64, &'l str), Option<(i64, &'l str)>);
        let mut switches: Vec<Span<'a>> = Vec::new();
        let mut losses: Vec<Span<'a>> = Vec::new();
        for event in events {
            let Some(micros) = event.micros() else {
                continue;
            };
            let at = (micros, event.time);
            let close = |spans: &mut Vec<Span<'a>>| {
                if let Some(open) = spans.last_mut().filter(|s| s.1.is_none()) {
                    open.1 = Some(at);
                }
            };
            if event.logged_in(color::HDR) && event.says(color::SWITCH_STARTED) {
                switches.push((at, None));
            } else if event.logged_in(color::HDR) && event.says(color::SWITCH_DONE) {
                close(&mut switches);
            } else if event.logged_in(KOKEWM_CORE) && event.says(GPU_LOST) {
                losses.push((at, None));
            } else if event.logged_in(KOKEWM_CORE) && event.says(GPU_RECOVERED) {
                close(&mut losses);
            }
        }
        let during = switches.iter().find_map(|&(start, end)| {
            let end = end?;
            losses.iter().find_map(|&(lost, rebuilt)| {
                let rebuilt = rebuilt?;
                (start.0 < lost.0 && rebuilt.0 < end.0).then_some((start, lost, rebuilt, end))
            })
        });
        let text = "the loss during the HDR switch (kokewm's log)";
        self.require(
            during.is_some(),
            match during {
                Some((start, lost, rebuilt, end)) => format!(
                    "{text}: the switch started {}, the loss {}, rebuilt {}, the switch ended {}",
                    start.1, lost.1, rebuilt.1, end.1
                ),
                None => format!(
                    "{text}: none of {} switches started before a loss and ended after its \
                     rebuild ({} losses)",
                    switches.len(),
                    losses.len()
                ),
            },
        );
    }

    /// s10-wsi (m5b-plan 7.1): the WSI client's swapchain `kind` of `format` and `space` as the
    /// helper ran it, by its `wsi-<kind>.log`: ended with exit 0, the pair among those the
    /// surface offered (`surface_format`), its swapchain made (`swapchain images=`) and all
    /// the frames asked presented with the last one waited for (`presented frames=…
    /// last_waited=`; `unsupported`, without a present wait, a note).
    fn check_wsi(
        &mut self,
        (kind, format, space): (&str, &str, &str),
        marks: &str,
        files: &RunFiles,
    ) {
        let exit = marks_utc(marks)
            .iter()
            .find_map(|(_, m)| m.strip_prefix(&format!("wsi {kind} end exit=")))
            .map(str::to_owned);
        let log = files
            .s10
            .wsi_logs
            .iter()
            .find(|(name, _)| *name == format!("wsi-{kind}.log"))
            .map(|(_, text)| text.as_str());
        let lines = || log.into_iter().flat_map(str::lines);
        let offered =
            lines().any(|l| l == format!("surface_format format={format} color_space={space}"));
        let images = lines().find_map(|l| l.strip_prefix("swapchain images=")?.parse::<u32>().ok());
        let presented = lines().find_map(|l| {
            let (frames, waited) = l
                .strip_prefix("presented frames=")?
                .split_once(" last_waited=")?;
            Some((frames.parse::<u64>().ok()?, waited))
        });
        let mut found = vec![
            exit.as_deref()
                .map_or("not run".to_owned(), |e| format!("exit {e}")),
        ];
        match log {
            None => found.push(format!("no wsi-{kind}.log")),
            Some(_) => found.extend([
                if offered { "offered" } else { "not offered" }.to_owned(),
                images.map_or("no swapchain".to_owned(), |n| {
                    format!("swapchain images={n}")
                }),
                presented.map_or("nothing presented".to_owned(), |(n, waited)| {
                    format!("presented {n} of {WSI_FRAMES}, last_waited={waited}")
                }),
            ]),
        }
        let passed = exit.as_deref() == Some("0")
            && offered
            && images.is_some_and(|n| n > 0)
            && presented.is_some_and(|(n, waited)| {
                n == WSI_FRAMES && (waited == "true" || waited == "unsupported")
            });
        self.require(
            passed,
            format!(
                "the WSI client's {kind} swapchain ({format} / {space}): {}",
                found.join(", ")
            ),
        );
        if presented.is_some_and(|(_, waited)| waited == "unsupported") {
            self.note(format!(
                "the WSI client's {kind} swapchain: its last present not waited for \
                 (last_waited=unsupported: no present wait)"
            ));
        }
    }

    /// s10-check: the description DP-2 is told by (`kokectl output DP-2 color`, m5b-plan Q4):
    /// PQ on BT.2020 with 203 cd/m² white; its target (the EDID's primaries) a note.
    fn check_output_color(&mut self, commands: &[KokectlCommand]) {
        let Some(color) = commands.iter().rfind(|c| c.args == "output DP-2 color") else {
            return self.require(false, "kokectl output DP-2 color: not asked".to_owned());
        };
        let first = color.answer.first().map_or("", String::as_str);
        let told = color.exit == Some(0)
            && first.starts_with("DP-2: st2084_pq, primaries bt2020")
            && color
                .answer
                .iter()
                .any(|l| l.contains("reference white 203 cd/m2"));
        self.require(
            told,
            format!("DP-2 told PQ on BT.2020 with 203 cd/m2 white: {first}"),
        );
        if let Some(target) = color
            .answer
            .iter()
            .find(|l| l.trim_start().starts_with("target:"))
        {
            self.note(format!(
                "DP-2's target (the EDID's, else the default): {}",
                target.trim()
            ));
        }
    }

    /// The patterns `step` (play, yuv) played, each by its start mark.
    fn check_played(&mut self, step: &str, patterns: &[&str], marks: &str) {
        let marks = marks_utc(marks);
        let missing: Vec<&str> = patterns
            .iter()
            .copied()
            .filter(|p| !marks.iter().any(|(_, m)| *m == format!("{step} {p} start")))
            .collect();
        self.require(
            missing.is_empty(),
            format!(
                "the patterns played ({step}): {} of {} (missing: {})",
                patterns.len() - missing.len(),
                patterns.len(),
                if missing.is_empty() {
                    "none".to_owned()
                } else {
                    missing.join(", ")
                }
            ),
        );
    }

    /// The surfaces of mpv (app_id `mpv`) in every `kokectl debug surfaces` the run asked
    /// (the helper's, 5 s into each pattern), each answer's lines noted; a run that asked
    /// none fails `what`.
    fn mpv_surfaces<'c>(
        &mut self,
        commands: &'c [KokectlCommand],
        what: &str,
    ) -> Vec<SurfaceLine<'c>> {
        let answers: Vec<&KokectlCommand> = commands
            .iter()
            .filter(|c| c.args == "debug surfaces" && c.exit == Some(0))
            .collect();
        if answers.is_empty() {
            self.require(
                false,
                format!("{what}: not evidenced, no kokectl debug surfaces answered in the run"),
            );
        }
        for answer in &answers {
            self.note_with(
                format!("kokectl debug surfaces at {}", answer.time),
                answer.answer.iter().cloned(),
            );
        }
        answers
            .iter()
            .flat_map(|c| c.answer.iter())
            .filter_map(|line| SurfaceLine::parse(line))
            .filter(|s| s.app_id == "mpv")
            .collect()
    }

    /// s10-mpv (m5b-plan 7.1): mpv's surface as kokeWM applied it: told PQ on BT.2020 in an
    /// RGB10 or FP16 buffer, decoded and composited (`kokectl debug surfaces`); its mastering
    /// display and MaxCLL a note (they come through Vulkan's HDR metadata).
    fn check_hdr_surface(&mut self, commands: &[KokectlCommand]) {
        let what = "mpv's surface told PQ on BT.2020 in RGB10 or FP16, decoded and composited";
        let surfaces = self.mpv_surfaces(commands, what);
        let told = surfaces.iter().find(|s| {
            s.description.starts_with("tf st2084_pq primaries bt2020 ")
                && HDR_BUFFERS.contains(&s.format)
                && s.decoded
                && s.scanout.starts_with("composited:")
        });
        self.require(
            told.is_some(),
            format!(
                "{what}: {}",
                told.map_or("none of mpv's surfaces", |s| s.line)
            ),
        );
        if let Some(s) = told {
            self.note(format!(
                "mpv's mastering display and MaxCLL (through Vulkan's HDR metadata): {}",
                if s.description.contains(" mastering ") {
                    "told"
                } else {
                    "not told"
                }
            ));
        }
    }

    /// s10-yuv (m5b-plan 7.2): mpv's NV12 and P010 surfaces as kokeWM applied them (`kokectl
    /// debug surfaces`): each decoded with its coefficients set, and no media compression
    /// (MC_CCS) in its modifier.
    fn check_yuv_surfaces(&mut self, commands: &[KokectlCommand]) {
        let surfaces = self.mpv_surfaces(commands, "mpv's NV12 and P010 surfaces");
        for format in ["NV12", "P010"] {
            let found = surfaces.iter().find(|s| {
                s.format == format
                    && s.decoded
                    && s.coefficients != "-"
                    && !s.modifier.contains("MC_CCS")
            });
            self.require(
                found.is_some(),
                format!(
                    "mpv's {format} surface decoded with its coefficients, without MC_CCS: {}",
                    found.map_or("none", |s| s.line)
                ),
            );
        }
    }

    /// s10-game (m5b-plan 7.4): the game's surface as kokeWM applied it (`kokectl debug
    /// surfaces`, which the user asks during the game): a surface not mpv's told PQ or scRGB
    /// (winewayland's), decoded and composited.
    fn check_game_surface(&mut self, commands: &[KokectlCommand]) {
        let answers: Vec<&KokectlCommand> = commands
            .iter()
            .filter(|c| c.args == "debug surfaces" && c.exit == Some(0))
            .collect();
        for answer in &answers {
            self.note_with(
                format!("kokectl debug surfaces at {}", answer.time),
                answer.answer.iter().cloned(),
            );
        }
        let told = answers
            .iter()
            .flat_map(|c| c.answer.iter())
            .filter_map(|line| SurfaceLine::parse(line))
            .find(|s| {
                s.app_id != "mpv"
                    && (s.description.starts_with("tf st2084_pq ")
                        || s.description.starts_with("tf ext_linear "))
                    && s.decoded
                    && s.scanout.starts_with("composited:")
            });
        self.require(
            told.is_some(),
            format!(
                "the game's surface told PQ or scRGB, decoded and composited: {}",
                match (told, answers.is_empty()) {
                    (Some(s), _) => s.line,
                    (None, true) => "no kokectl debug surfaces answered in the run",
                    (None, false) => "none of the surfaces",
                }
            ),
        );
    }

    /// s10-portal (m5b-plan 7.4): the screen casts of the run (the portal's: OBS's) ended
    /// without a missed frame (`a screen cast stopped` or `ended`, with `frames` and `missed`);
    /// their path's switches between the clip and the tone map (`tone_switches`) are a note,
    /// the jump at each the user's to see in the recording.
    fn check_casts(&mut self, events: &[LogEvent<'_>]) {
        let ended: Vec<(Option<u64>, Option<u64>, Option<u64>)> = events
            .iter()
            .filter(|e| {
                e.logged_in(KOKEWM_CORE)
                    && (e.says("a screen cast stopped") || e.says("a screen cast ended"))
            })
            .map(|e| {
                let count = |key| e.field(key).and_then(|v| v.parse::<u64>().ok());
                (count("frames"), count("missed"), count("tone_switches"))
            })
            .collect();
        let started = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("a screen cast started"))
            .count();
        let clean = !ended.is_empty()
            && ended
                .iter()
                .all(|&(frames, missed, _)| frames.is_some_and(|f| f > 0) && missed == Some(0));
        let shown = |v: &Option<u64>| v.map_or("?".to_owned(), |v| v.to_string());
        let counts: Vec<String> = ended
            .iter()
            .map(|(frames, missed, _)| {
                format!("{} frames, {} missed", shown(frames), shown(missed))
            })
            .collect();
        let switches: Vec<String> = ended.iter().map(|(_, _, s)| shown(s)).collect();
        self.require(
            clean,
            format!(
                "the portal's screen casts ended without a missed frame: {started} started, {} \
                 ended ({})",
                ended.len(),
                if counts.is_empty() {
                    "none".to_owned()
                } else {
                    counts.join("; ")
                }
            ),
        );
        self.note(format!(
            "the casts' switches between the clip and the tone map: {} (each jump the user's, \
             in the recording)",
            if switches.is_empty() {
                "none ended".to_owned()
            } else {
                switches.join(", ")
            }
        ));
    }

    /// s10-capture (m5b-plan 7.2): both shots taken, and the tone mapped frames of the capture
    /// sessions that ended in each (`capture session ended … hdr_tonemapped_frames=`): none in
    /// the plain one, some in the HDR one. A log without the count (a build before J-3182)
    /// fails the row.
    fn check_shots(&mut self, events: &[LogEvent<'_>], marks: &str) {
        let marks = marks_utc(marks);
        let section = |name: &str| {
            let from = marks
                .iter()
                .find(|(_, m)| *m == format!("shot {name} start"))
                .map(|(t, _)| *t)?;
            let (to, ok) = marks
                .iter()
                .find(|(_, m)| m.starts_with(&format!("shot {name} end")))
                .map(|(t, m)| (*t, m.contains(" end ok")))?;
            Some((from, to, ok))
        };
        let ended: Vec<(i64, Option<u64>)> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("capture session ended"))
            .filter_map(|e| {
                let frames = e
                    .field("hdr_tonemapped_frames")
                    .and_then(|v| v.parse().ok());
                Some((e.micros()?, frames))
            })
            .collect();
        let counted = ended.iter().any(|(_, frames)| frames.is_some());
        for (name, tone_mapped) in [("plain", false), ("hdr", true)] {
            let Some((from, to, ok)) = section(name) else {
                self.require(false, format!("the {name} shot: not taken"));
                continue;
            };
            self.require(
                ok,
                format!("the {name} shot: {}", if ok { "taken" } else { "failed" }),
            );
            if !counted {
                continue;
            }
            // The session ends once grim has its frame: within a second of the shot's end.
            let counts: Vec<u64> = ended
                .iter()
                .filter(|(t, _)| *t >= from && *t <= to + 1_000_000)
                .filter_map(|(_, f)| *f)
                .collect();
            if counts.is_empty() {
                self.require(
                    false,
                    format!("the {name} shot: no capture session with its counts ended in it"),
                );
                continue;
            }
            let frames: u64 = counts.iter().sum();
            self.require(
                (frames > 0) == tone_mapped,
                format!(
                    "the {name} shot: {frames} tone mapped frames (expected {})",
                    if tone_mapped {
                        "some: the tone mapping path"
                    } else {
                        "none: the clip path"
                    }
                ),
            );
        }
        if !counted {
            self.require(
                false,
                "the capture's tone mapped frames: not evidenced, no capture session ended line \
                 with hdr_tonemapped_frames"
                    .to_owned(),
            );
        }
    }

    /// s10-144 (m5b-plan 7.3, PR-26): drm.debug held by its guard (`drm-debug.log`; whether it
    /// was set and set back is `check_drm_debug`'s), and the four facts apart: the framebuffer's
    /// format (kokewm's `scanout buffer`), the `max bpc` property (its `connector color`), and
    /// the pipe's bpp with the DP link (drm.debug's computations of DP-2).
    fn check_rate_144(&mut self, events: &[LogEvent<'_>], files: &RunFiles) {
        self.require(
            files.drm_debug_log.is_some(),
            format!(
                "drm.debug held by its guard: {}",
                if files.drm_debug_log.is_some() {
                    "drm-debug.log"
                } else {
                    "no drm-debug.log"
                }
            ),
        );
        let ten_bit: Vec<&str> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("scanout buffer"))
            .filter_map(|e| e.field("fourcc"))
            .filter(|f| TEN_BIT.contains(f))
            .collect();
        self.require(
            !ten_bit.is_empty(),
            format!(
                "the framebuffer's format: 10 bits ({})",
                ten_bit.first().unwrap_or(&"none")
            ),
        );
        let bpc10 = events
            .iter()
            .any(|e| e.says("connector color") && e.field("max_bpc") == Some("10"));
        self.require(bpc10, format!("the max bpc property: 10 ({bpc10})"));
        let dp2: Vec<_> = files
            .kernel_log
            .as_deref()
            .map(link_computations)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c.connector.as_deref() == Some(DP2))
            .collect();
        self.require(
            !dp2.is_empty(),
            format!(
                "DP-2's pipe bpp and DP link (drm.debug): {}",
                dp2.last().map_or("none".to_owned(), |c| c.to_string())
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{S10Row, session_summary};
    use crate::tty_report::Report;
    use crate::tty_report::run_dir::{RunFiles, S9Files};

    const BUILD: &str = "61ddb5c160b9-e3b0c44298fc-e3b0c44298fc";

    fn artifacts() -> String {
        let sha = "a".repeat(64);
        format!(
            "build: {BUILD}\ncommit: {}\nkokewm sha256: {sha}\nconfig sha256: {sha}\nhost build: \
             {BUILD}\nKokeSdkApi: 2\nkokectl sha256: {sha}\nsmithay: {} patch sha256 {sha}\n\
             policy sha256: {sha}\npackages sha256: {sha}\npatterns sha256: {sha}\n",
            "c".repeat(40),
            "d".repeat(40)
        )
    }

    fn stats(lines: &[(&str, u64, &str)]) -> String {
        lines
            .iter()
            .map(|(head, t, columns)| {
                format!(
                    "output={head} t_render={t} t_frame_done={} {columns}\n",
                    t + 1000
                )
            })
            .collect()
    }

    fn run(run: &str, stats_text: String, marks: &str, kokectl: &str, log: &str) -> RunFiles {
        RunFiles {
            name: format!("20261022-010000-{run}"),
            run: run.to_owned(),
            build: Some(BUILD.to_owned()),
            clock: Some(
                "clock: realtime_ns=1792630800000000000 monotonic_ns=1000000000".to_owned(),
            ),
            end_clock: Some(
                "clock: realtime_ns=1792630900000000000 monotonic_ns=101000000000".to_owned(),
            ),
            stats: Some(stats_text),
            kokewm_log: Some(log.to_owned()),
            kokectl_log: Some(kokectl.to_owned()),
            run_artifacts: Some(artifacts()),
            s9: S9Files {
                marks: Some(marks.to_owned()),
                ..S9Files::default()
            },
            ..RunFiles::default()
        }
    }

    /// A report of `name` with no check yet.
    fn empty_report(name: &str) -> Report {
        Report {
            name: name.to_owned(),
            checks: Vec::new(),
        }
    }

    /// The line of `report` that starts (after its verdict) with `start`: whether it passed,
    /// and its text.
    fn line(report: &Report, start: &str) -> (bool, String) {
        let all = report.to_string();
        let found = all
            .lines()
            .find(|l| l.len() > 8 && l[8..].starts_with(start))
            .unwrap_or_else(|| panic!("no {start} in {all}"));
        (found[..6].trim() == "ok", found[8..].to_owned())
    }

    const HDR_DP2: &str =
        "primary=composited overlays=0/0 cursor=composited:HdrOutput vrr=off/off/off/off";
    const SDR_PLANE: &str = "primary=composited overlays=0/0 cursor=plane vrr=off/off/off/off";

    /// The first line binds the run to its build, the configuration, the staged policy host,
    /// the held packages and the test patterns' manifest (m5b-s10 1.4); a record without them
    /// fails it.
    #[test]
    fn the_first_line_binds_the_build_the_packages_and_the_patterns() {
        let files = run(
            "s10-sdr",
            stats(&[("DP-2", 1, HDR_DP2), ("DP-4", 2, SDR_PLANE)]),
            "",
            "",
            "",
        );
        let mut report = empty_report("first-line");
        report.check_s10_artifacts(&files);
        let (passed, text) = line(&report, "artifacts (m5b-plan 7.0): build ");
        assert!(passed, "{text}");
        assert!(
            text.contains(" policy=") && text.contains(" patterns="),
            "{text}"
        );

        let mut files = files;
        files.run_artifacts = Some(artifacts().replace("patterns sha256: ", "patterns: "));
        let mut report = empty_report("first-line");
        report.check_s10_artifacts(&files);
        let (passed, text) = line(&report, "artifacts (m5b-plan 7.0): ");
        assert!(!passed && text.contains("patterns sha256"), "{text}");
    }

    /// DP-2 in HDR scans nothing out and composites the cursor for HdrOutput (ADR-029 decision
    /// 27, ADR-009); the SDR heads' cursors on their planes; s10-check's answer of the
    /// description DP-2 is told by; s10-sdr's four marks of question (v).
    #[test]
    fn s10_check_and_s10_sdr_need_dp2_composited_and_the_sdr_cursors_on_their_planes() {
        let kokectl = "2026-10-22T01:00:05.000000Z exit=0 kokectl output DP-2 color\n  | DP-2: \
                       st2084_pq, primaries bt2020 (R 0.708,0.292 G 0.17,0.797 B 0.131,0.046 W \
                       0.3127,0.329)\n  |   luminance 0-10000 cd/m2, reference white 203 cd/m2\n  \
                       |   target: primaries R 0.6787,0.3125 G 0.2754,0.6445 B 0.1494,0.0605 W \
                       0.3125,0.3291, luminance 0.1064-1107.1 cd/m2\n";
        let good = stats(&[
            ("DP-2", 1_000_000_000, HDR_DP2),
            ("DP-4", 1_000_000_001, SDR_PLANE),
            ("HDMI-A-2", 1_000_000_002, SDR_PLANE),
        ]);
        let files = run("s10-check", good.clone(), "", kokectl, "");
        let mut report = empty_report("s10-check");
        report.check_s10_row(S10Row::Check, &[], &files, &["HDMI-A-2", "DP-2", "DP-4"]);
        assert!(report.passed(), "{report}");
        assert!(line(&report, "DP-2 told PQ on BT.2020").0);

        let scanned = stats(&[(
            "DP-2",
            1_000_000_000,
            "primary=scanout overlays=0/0 cursor=plane vrr=off/off/off/off",
        )]);
        let files = run("s10-check", scanned, "", "", "");
        let mut report = empty_report("s10-check");
        report.check_s10_row(S10Row::Check, &[], &files, &["DP-2"]);
        assert!(
            !line(&report, "DP-2 in HDR over the whole run").0,
            "{report}"
        );
        assert!(!line(&report, "kokectl output DP-2 color").0, "{report}");

        let marks = "2026-10-22T01:00:10.000000Z v-a\n2026-10-22T01:00:11.000000Z v-b\n\
                     2026-10-22T01:00:12.000000Z v-c\n";
        let files = run("s10-sdr", good, marks, "", "");
        let mut report = empty_report("s10-sdr");
        report.check_s10_row(S10Row::Sdr, &[], &files, &["HDMI-A-2", "DP-2", "DP-4"]);
        let (passed, text) = line(&report, "ADR-009's question (v): the arrow placed");
        assert!(!passed && text.contains("missing: v-d"), "{text}");
    }

    /// `kokectl debug surfaces` as kokectl prints it (`surface_line`), one answer of `lines`.
    fn surfaces_asked(lines: &[&str]) -> String {
        let mut log = "2026-10-22T01:00:15.000000Z exit=0 kokectl debug surfaces\n".to_owned();
        for line in lines {
            log.push_str(&format!("  | {line}\n"));
        }
        log
    }

    const MPV_PQ: &str = "6a1e0f00.3 mpv toplevel: format AB30 modifier I915_4_TILED; tf st2084_pq \
                          primaries bt2020 luminance 0.005-10000 white 203 mastering R \
                          0.708,0.292 G 0.17,0.797 B 0.131,0.046 W 0.3127,0.329 \
                          mastering_luminance 0.005-1000 max_cll 1000; alpha \
                          premultiplied_electrical coefficients - range - chroma -; decoded; \
                          scanout composited:color-managed";
    const FOOT: &str = "6a1e0f00.1 foot toplevel: format AR24 modifier -; untagged; alpha \
                        premultiplied_electrical coefficients - range - chroma -; as-is; scanout \
                        eligible";

    /// The YUV surface of mpv in `format` with `modifier`.
    fn mpv_yuv(format: &str, modifier: &str) -> String {
        format!(
            "6a1e0f00.4 mpv subsurface: format {format} modifier {modifier}; untagged; alpha \
             premultiplied_electrical coefficients bt709 range limited chroma type_0; decoded; \
             scanout composited:format"
        )
    }

    /// The rows' numbers (m5b-plan 7.1, 7.2; J-3182): s10-mpv needs mpv's surface told PQ on
    /// BT.2020 in RGB10 or FP16, decoded and composited, s10-yuv mpv's NV12 and P010 surfaces
    /// decoded with their coefficients and without MC_CCS (both from `kokectl debug surfaces`,
    /// failing without an answer), s10-yuv VA-API in mpv's logs, s10-capture both shots and no
    /// tone mapped frame in the plain shot and some in the HDR shot (the `capture session
    /// ended` line's count, failing without it).
    #[test]
    fn the_rows_need_their_numbers() {
        let dp2 = stats(&[("DP-2", 1_000_000_000, HDR_DP2)]);
        let marks: String = super::MPV_PATTERNS
            .iter()
            .enumerate()
            .map(|(i, p)| format!("2026-10-22T01:00:{:02}.000000Z play {p} start\n", 10 + i))
            .collect();
        let mpv_row = |kokectl: &str| {
            let files = run("s10-mpv", dp2.clone(), &marks, kokectl, "");
            let mut report = empty_report("s10-mpv");
            report.check_s10_row(S10Row::Mpv, &[], &files, &["DP-2"]);
            report
        };
        let report = mpv_row("");
        assert!(
            line(&report, "the patterns played (play): 5 of 5").0,
            "{report}"
        );
        let (passed, text) = line(&report, "mpv's surface told PQ");
        assert!(
            !passed && text.contains("no kokectl debug surfaces"),
            "{text}"
        );
        let report = mpv_row(&surfaces_asked(&[FOOT, MPV_PQ]));
        assert!(report.passed(), "{report}");
        assert!(
            report.to_string().contains(
                "mastering display and MaxCLL (through Vulkan's HDR \
                                         metadata): told"
            ),
            "{report}"
        );
        let scanned = MPV_PQ.replace("composited:color-managed", "eligible");
        let sdr = MPV_PQ.replace("format AB30", "format AR24");
        for wrong in [scanned.as_str(), sdr.as_str(), FOOT] {
            let report = mpv_row(&surfaces_asked(&[wrong]));
            assert!(
                !line(&report, "mpv's surface told PQ").0,
                "{wrong}: {report}"
            );
        }

        let marks = "2026-10-22T01:00:10.000000Z yuv sdr-nv12-motion start\n\
                     2026-10-22T01:00:20.000000Z yuv hdr10-motion start\n";
        let yuv_row = |kokectl: &str| {
            let mut files = run("s10-yuv", dp2.clone(), marks, kokectl, "");
            files.s10.mpv_logs = vec![
                (
                    "yuv-sdr-nv12-motion.log".to_owned(),
                    "[vd] Using hardware decoding (vaapi).\n".to_owned(),
                ),
                (
                    "yuv-hdr10-motion.log".to_owned(),
                    "[vd] Using software decoding.\n".to_owned(),
                ),
            ];
            let mut report = empty_report("s10-yuv");
            report.check_s10_row(S10Row::Yuv, &[], &files, &["DP-2"]);
            report
        };
        let both = [
            mpv_yuv("NV12", "I915_4_TILED"),
            mpv_yuv("P010", "I915_4_TILED"),
        ];
        let report = yuv_row(&surfaces_asked(&[both[0].as_str(), both[1].as_str()]));
        assert!(
            line(&report, "sdr-nv12-motion: mpv decoded through VA-API").0,
            "{report}"
        );
        assert!(
            !line(&report, "hdr10-motion: mpv decoded through VA-API").0,
            "{report}"
        );
        for format in ["NV12", "P010"] {
            assert!(
                line(&report, &format!("mpv's {format} surface decoded")).0,
                "{report}"
            );
        }
        let compressed = mpv_yuv("P010", "I915_4_TILED_DG2_MC_CCS");
        let report = yuv_row(&surfaces_asked(&[both[0].as_str(), compressed.as_str()]));
        assert!(line(&report, "mpv's NV12 surface decoded").0, "{report}");
        assert!(!line(&report, "mpv's P010 surface decoded").0, "{report}");
        let report = yuv_row("");
        assert!(!line(&report, "mpv's NV12 and P010 surfaces").0, "{report}");

        let marks = "2026-10-22T01:00:10.000000Z shot plain start\n\
                     2026-10-22T01:00:11.000000Z shot plain end ok sha256=x\n\
                     2026-10-22T01:00:20.000000Z shot hdr start\n\
                     2026-10-22T01:00:21.000000Z shot hdr end ok sha256=y\n";
        let ended = |plain: u64, hdr: u64, field: bool| {
            let f = |n: u64| {
                if field {
                    format!(" frames=1 hdr_clipped=0 hdr_tonemapped_frames={n}")
                } else {
                    String::new()
                }
            };
            format!(
                "2026-10-22T01:00:11.200000Z  INFO kokewm_core::app::capture::session_log: capture \
                 session ended session=1 pid=9 exe=/usr/bin/grim source=output sink=image-copy{}\n\
                 2026-10-22T01:00:21.200000Z  INFO kokewm_core::app::capture::session_log: capture \
                 session ended session=2 pid=10 exe=/usr/bin/grim source=output sink=image-copy{}\n",
                f(plain),
                f(hdr)
            )
        };
        for (log, passes, uncounted) in [
            (ended(0, 0, false), false, true),
            (ended(0, 1, true), true, false),
            (ended(1, 1, true), false, false),
        ] {
            let files = run("s10-capture", dp2.clone(), marks, "", &log);
            let events = crate::tty_report::kokewm_log::events(&log);
            let mut report = empty_report("s10-capture");
            report.check_s10_row(S10Row::Capture, &events, &files, &["DP-2"]);
            assert_eq!(report.passed(), passes, "{log}: {report}");
            assert_eq!(
                report
                    .to_string()
                    .contains("the capture's tone mapped frames: not evidenced"),
                uncounted,
                "{report}"
            );
        }
    }

    /// The log time `s` seconds after the S10 fixtures' start (01:00:00 UTC, 1 s of
    /// CLOCK_MONOTONIC in their clock line).
    fn at(s: f64) -> String {
        let micros = (s * 1e6).round() as i64;
        format!(
            "2026-10-22T01:{:02}:{:02}.{:06}Z",
            micros / 60_000_000,
            micros / 1_000_000 % 60,
            micros % 1_000_000
        )
    }

    /// How the HDR switch of an s10-lost copy goes: it starts at `start` and ends at `end`
    /// (seconds) showing `shows`.
    struct LostSwitch {
        start: f64,
        end: f64,
        shows: &'static str,
    }

    /// When s10-lost's copy injects its fifth loss (`sh s10.sh lost switch`), rebuilt 0.4 s
    /// later; the other four are at 10, 50, 90 and 130 s.
    const FIFTH_LOSS: f64 = 170.0;

    /// A copy of an s10-lost run (m5b-plan 7.2): DP-2 in HDR from the start, five injected
    /// losses each rebuilt 0.4 s later (the third with every monitor off, the fifth during the
    /// helper's `hdr toggle`: `switch`), DP-2's frames composited for HDR until 169 s and
    /// `after` from 171 s, one of them `scanned` (s) on its plane instead.
    fn lost_run(switch: &LostSwitch, after: &str, scanned: Option<u64>) -> RunFiles {
        let mut log = vec![
            format!(
                "{}  INFO kokewm: kokewm starting build={BUILD}",
                at(0.000_001)
            ),
            format!(
                "{}  INFO kokewm_core::backend::tty::kms: connector color colorspace=Bt2020Rgb \
                 hdr_metadata=\"eotf=ST2084 max_cll=1107 max_fall=972\" max_bpc=10 \
                 vrr_enabled=false connector=521",
                at(0.25)
            ),
        ];
        let mut marks = Vec::new();
        for (n, s) in [10.0, 50.0, 90.0, 130.0, FIFTH_LOSS]
            .into_iter()
            .enumerate()
        {
            let n = n + 1;
            let kind = match n {
                3 => " dpms",
                5 => " switch",
                _ => "",
            };
            marks.push(format!("{} lost {n} start{kind}\n", at(s - 0.01)));
            log.push(format!(
                "{}  WARN kokewm_core::app::recovery: gpu lost cause=Injected",
                at(s)
            ));
            log.push(format!(
                "{}  INFO kokewm_core::app::recovery: gpu recovered n={n} epoch={n} \
                 timeline_from=420 outcome=idle devices=1",
                at(s + 0.4)
            ));
            marks.push(format!("{} lost {n} end\n", at(s + 0.5)));
        }
        log.push(format!(
            "{}  INFO kokewm_core::app::tty::hdr: color switch n=1 from=\"hdr\" to=\"sdr\"",
            at(switch.start)
        ));
        log.push(format!(
            "{}  INFO kokewm_core::app::tty::hdr: color switch done n=1 from=\"hdr\" to=\"sdr\" \
             shows=\"{}\" rolled_back={} rollback_failed=false completed_on_resume=false \
             black_ms=7.7 apply_ms=405.9 set_format_ms=0.2 first_frame=\"flip\" \
             first_frame_ms=31.1 link_status=\"good\" vrr_enabled=false total_ms=445.0",
            at(switch.end),
            switch.shows,
            switch.shows != "sdr"
        ));
        log.sort();
        log.push(format!(
            "{}  INFO kokewm_core::app::actions: exiting on a binding",
            at(199.0)
        ));
        let mut stats_text = String::new();
        for s in 1..=198u64 {
            let t = 1_000_000_000 + s * 1_000_000_000;
            let dp2 = match s {
                _ if Some(s) == scanned => {
                    SDR_PLANE.replace("primary=composited", "primary=scanout")
                }
                ..=169 => HDR_DP2.to_owned(),
                170 => continue,
                _ => after.to_owned(),
            };
            stats_text += &stats(&[("DP-2", t, dp2.as_str()), ("DP-4", t + 1, SDR_PLANE)]);
        }
        marks.sort();
        let kokectl = format!(
            "{} exit=0 kokectl output DP-2 hdr toggle\n",
            at(FIFTH_LOSS + 0.5)
        );
        run(
            "s10-lost",
            stats_text,
            &marks.concat(),
            &kokectl,
            &(log.join("\n") + "\n"),
        )
    }

    /// s10-lost (m5b-plan 7.2; CP-M5b-5 L4-2): its fifth loss falls in the helper's switch
    /// from HDR, which ends in SDR after the rebuild as L3's loss in the middle of the switch
    /// does (`a_loss_at_each_failure_stage_with_color_windows_on_the_screens`). DP-2 composites
    /// while it shows HDR by kokewm's log and may scan out after the switch; a switch that ended
    /// before the loss, a rolled back one and a scanout while DP-2 shows HDR fail the run.
    #[test]
    fn s10_lost_takes_its_switch_to_sdr_with_the_loss_in_its_middle() {
        let middle = LostSwitch {
            start: FIFTH_LOSS - 0.1,
            end: FIFTH_LOSS + 0.7,
            shows: "sdr",
        };
        let sdr_after = SDR_PLANE.replace("primary=composited", "primary=scanout");
        let report = Report::of(&lost_run(&middle, &sdr_after, None)).unwrap();
        for start in [
            "HDR switches: to SDR (expected to SDR)",
            "color restore at the exit: none (expected none)",
            "DP-2 in HDR over its HDR periods by kokewm's log",
            "the loss during the HDR switch",
            "a loss during switch",
            "a loss during dpms",
        ] {
            assert!(line(&report, start).0, "{start}: {report}");
        }

        let before = LostSwitch {
            start: FIFTH_LOSS - 0.9,
            end: FIFTH_LOSS - 0.4,
            ..middle
        };
        let report = Report::of(&lost_run(&before, &sdr_after, None)).unwrap();
        assert!(
            !line(&report, "the loss during the HDR switch").0,
            "the switch ended before the loss: {report}"
        );

        let rolled_back = LostSwitch {
            shows: "hdr",
            ..middle
        };
        let report = Report::of(&lost_run(&rolled_back, &sdr_after, None)).unwrap();
        assert!(!line(&report, "HDR switches:").0, "{report}");
        assert!(
            !line(&report, "DP-2 in HDR over its HDR periods").0,
            "DP-2 shows HDR again after the rollback: {report}"
        );

        let report = Report::of(&lost_run(&middle, &sdr_after, Some(100))).unwrap();
        assert!(
            !line(&report, "DP-2 in HDR over its HDR periods").0,
            "a scanout while DP-2 shows HDR: {report}"
        );
    }

    /// What the WSI client logs of a swapchain of `format` and `space` that presented
    /// `presented` (m5b-plan E1's lines).
    fn wsi_log(format: &str, space: &str, presented: &str) -> String {
        format!(
            "device name=Intel(R) Arc(tm) A770 Graphics (DG2)\nsurface_format \
             format=A2B10G10R10_UNORM_PACK32 color_space=SRGB_NONLINEAR\nsurface_format \
             format={format} color_space={space}\nswapchain images=4\npresented {presented}\n"
        )
    }

    /// s10-wsi (m5b-plan 7.1; CP-M5b-5 L4-3): both swapchains, RGB10 / PQ and FP16 / scRGB
    /// (feature 6 is offered: J-3206), each ended with exit 0, its pair offered, its swapchain
    /// made and all of its 1800 frames presented with the last one waited for (`unsupported`
    /// a note); ready2 is a note (no wire record in a TTY run).
    #[test]
    fn s10_wsi_needs_both_swapchains_presented() {
        let dp2 = stats(&[("DP-2", 1_000_000_000, HDR_DP2)]);
        let marks = |scrgb: &str| {
            format!(
                "2026-10-22T01:00:10.000000Z wsi hdr10 start\n\
                 2026-10-22T01:00:41.000000Z wsi hdr10 end exit=0\n{scrgb}"
            )
        };
        let scrgb_ran = |exit: &str| {
            format!(
                "2026-10-22T01:00:50.000000Z wsi scrgb start\n\
                 2026-10-22T01:01:21.000000Z wsi scrgb end exit={exit}\n"
            )
        };
        let hdr10 = wsi_log(
            "A2B10G10R10_UNORM_PACK32",
            "HDR10_ST2084_EXT",
            "frames=1800 last_waited=true",
        );
        let scrgb =
            |presented: &str| wsi_log("R16G16B16A16_SFLOAT", "EXTENDED_SRGB_LINEAR_EXT", presented);
        let wsi_row = |marks: &str, scrgb_log: Option<String>| {
            let mut files = run("s10-wsi", dp2.clone(), marks, "", "");
            files.s10.wsi_logs = [Some(("wsi-hdr10.log".to_owned(), hdr10.clone()))]
                .into_iter()
                .chain([scrgb_log.map(|l| ("wsi-scrgb.log".to_owned(), l))])
                .flatten()
                .collect();
            let mut report = empty_report("s10-wsi");
            report.check_s10_row(S10Row::Wsi, &[], &files, &["DP-2"]);
            report
        };
        let good = scrgb("frames=1800 last_waited=true");
        let report = wsi_row(&marks(&scrgb_ran("0")), Some(good.clone()));
        assert!(report.passed(), "{report}");
        for start in [
            "the WSI client's hdr10 swapchain (A2B10G10R10_UNORM_PACK32 / HDR10_ST2084_EXT)",
            "the WSI client's scrgb swapchain (R16G16B16A16_SFLOAT / EXTENDED_SRGB_LINEAR_EXT)",
        ] {
            let (passed, text) = line(&report, start);
            assert!(
                passed
                    && text.contains("swapchain images=4")
                    && text.contains("presented 1800 of 1800"),
                "{text}"
            );
        }
        assert!(report.to_string().contains("ready2"), "{report}");
        let report = wsi_row(
            &marks(&scrgb_ran("0")),
            Some(scrgb("frames=1800 last_waited=unsupported")),
        );
        assert!(report.passed(), "{report}");
        assert!(
            report.to_string().contains("last_waited=unsupported"),
            "{report}"
        );

        let not_offered = good.replace("format=R16G16B16A16_SFLOAT ", "format=R8G8B8A8_SRGB ");
        for (why, marks, log) in [
            ("not run", marks(""), Some(good.clone())),
            (
                "missing (exit 2)",
                marks(&scrgb_ran("2")),
                Some("surface_format format=A2B10G10R10_UNORM_PACK32 color_space=SRGB_NONLINEAR\nmissing\n".to_owned()),
            ),
            ("no wsi-scrgb.log", marks(&scrgb_ran("0")), None),
            (
                "nothing presented",
                marks(&scrgb_ran("0")),
                Some(scrgb("frames=0 last_waited=true")),
            ),
            (
                "the last one not waited for",
                marks(&scrgb_ran("0")),
                Some(scrgb("frames=1800 last_waited=false")),
            ),
            ("the pair not offered", marks(&scrgb_ran("0")), Some(not_offered)),
        ] {
            let report = wsi_row(&marks, log);
            assert!(
                !line(&report, "the WSI client's scrgb swapchain").0,
                "{why}: {report}"
            );
            assert!(
                line(&report, "the WSI client's hdr10 swapchain").0,
                "{why}: {report}"
            );
        }

        let script = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/tty-run.sh"
        ));
        assert!(
            script.contains(&format!("--frames {}", super::WSI_FRAMES)),
            "the helper's wsi asks the frames the row counts"
        );
        let client = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../kokewm-core/examples/wsi_client/main.rs"
        ));
        for written in [
            "\"surface_format format={:?} color_space={:?}\"",
            "\"swapchain images={}\"",
            "\"presented frames={} last_waited={waited}\"",
        ] {
            assert!(
                client.contains(written),
                "the WSI client writes the lines the row reads: {written}"
            );
        }
    }

    /// s10-capture's counts are each shot's own (CP-M5b-5 L4-8, L4b-4): a shot without a
    /// counted capture session ending in it fails, so a plain shot no session served does not
    /// pass as the clip path's 0.
    #[test]
    fn an_s10_capture_shot_needs_its_own_counted_session() {
        let dp2 = stats(&[("DP-2", 1_000_000_000, HDR_DP2)]);
        let marks = "2026-10-22T01:00:10.000000Z shot plain start\n\
                     2026-10-22T01:00:11.000000Z shot plain end ok sha256=x\n\
                     2026-10-22T01:00:20.000000Z shot hdr start\n\
                     2026-10-22T01:00:21.000000Z shot hdr end ok sha256=y\n";
        let hdr_only = "2026-10-22T01:00:21.200000Z  INFO kokewm_core::app::capture::session_log: \
                        capture session ended session=2 pid=10 exe=/usr/bin/grim source=output \
                        sink=image-copy frames=1 hdr_clipped=0 hdr_tonemapped_frames=1\n";
        let files = run("s10-capture", dp2, marks, "", hdr_only);
        let events = crate::tty_report::kokewm_log::events(hdr_only);
        let mut report = empty_report("s10-capture");
        report.check_s10_row(S10Row::Capture, &events, &files, &["DP-2"]);
        assert!(!report.passed(), "{report}");
        let (passed, text) = line(&report, "the plain shot: no capture session");
        assert!(!passed, "{text}: {report}");
        assert!(
            line(&report, "the hdr shot: 1 tone mapped frames").0,
            "{report}"
        );
    }

    /// S10-2's rows (m5b-plan 7.4; J-3190): s10-game needs the game's surface (not mpv's)
    /// told PQ or scRGB, decoded and composited (`kokectl debug surfaces`); s10-portal the
    /// portal's casts ended without a missed frame (their end lines' counts); s10-chromium
    /// records its surfaces and is not judged by them.
    #[test]
    fn s10_2s_rows_need_the_games_surface_and_casts_without_misses() {
        let dp2 = stats(&[("DP-2", 1_000_000_000, HDR_DP2)]);
        let game = "6a1e0f00.9 steam_app_1086940 toplevel: format AB4H modifier I915_4_TILED; tf \
                    ext_linear primaries srgb luminance 0-80 white 80; alpha \
                    premultiplied_electrical coefficients - range - chroma -; decoded; scanout \
                    composited:color-managed";
        let game_row = |kokectl: &str| {
            let files = run("s10-game", dp2.clone(), "", kokectl, "");
            let mut report = empty_report("s10-game");
            report.check_s10_row(S10Row::Game, &[], &files, &["DP-2"]);
            report
        };
        assert!(game_row(&surfaces_asked(&[FOOT, game])).passed());
        for wrong in [FOOT, MPV_PQ] {
            let report = game_row(&surfaces_asked(&[wrong]));
            assert!(!line(&report, "the game's surface").0, "{wrong}: {report}");
        }
        let (passed, text) = line(&game_row(""), "the game's surface");
        assert!(
            !passed && text.contains("no kokectl debug surfaces"),
            "{text}"
        );

        let cast = |stopped: &str| {
            format!(
                "2026-10-22T01:00:10.000000Z  INFO kokewm_core::app::screencast: a screen cast \
                 started cast=1 key=Output(OutputId(2)) cursor=Embedded width=3840 \
                 height=2160\n2026-10-22T01:02:10.000000Z  INFO kokewm_core::app::screencast: \
                 a screen cast stopped cast=1{stopped}\n"
            )
        };
        for (log, passes, switches) in [
            (
                cast(" frames=7200 missed=0 late=3 tone_switches=2"),
                true,
                "2",
            ),
            (cast(" frames=7200 missed=2 late=0"), false, "?"),
            (cast(""), false, "?"),
            (String::new(), false, "none ended"),
        ] {
            let files = run("s10-portal", dp2.clone(), "", "", &log);
            let events = crate::tty_report::kokewm_log::events(&log);
            let mut report = empty_report("s10-portal");
            report.check_s10_row(S10Row::Portal, &events, &files, &["DP-2"]);
            assert_eq!(report.passed(), passes, "{log}: {report}");
            let noted = format!("the clip and the tone map: {switches} (");
            assert!(report.to_string().contains(&noted), "{noted}: {report}");
        }

        let chromium = "6a1e0f00.12 chromium toplevel: format AB30 modifier I915_4_TILED; \
                        untagged; alpha premultiplied_electrical coefficients - range - chroma -; \
                        as-is; scanout composited:format";
        for kokectl in [String::new(), surfaces_asked(&[chromium])] {
            let files = run("s10-chromium", dp2.clone(), "", &kokectl, "");
            let mut report = empty_report("s10-chromium");
            report.check_s10_row(S10Row::Chromium, &[], &files, &["DP-2"]);
            assert!(report.passed(), "{report}");
        }
    }

    /// s10-144 (PR-26): the four facts apart; without drm-debug.log, a 10-bit buffer, max bpc
    /// 10 or DP-2's link computation the row fails.
    #[test]
    fn s10_144_records_the_four_facts_apart() {
        let log = "2026-10-22T01:00:01.000000Z  INFO kokewm_core::output::drm::kms: scanout \
                   buffer fourcc=XR30 modifier=0x100000000000009 modifier_name=I915_4_TILED \
                   candidates=[]\n2026-10-22T01:00:01.100000Z  INFO kokewm_core::backend::tty::kms: \
                   connector color colorspace=BT2020_RGB max_bpc=10\n";
        let kernel = "[ 5400.000100] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check \
                      [i915]] [CONNECTOR:521:DP-2] Limiting display bpp to 30 (EDID bpp 30, max \
                      requested bpp 30, max platform bpp 36)\n[ 5400.000200] archlinux kernel: \
                      i915 0000:03:00.0: [drm:intel_dp_compute_config_limits [i915]] \
                      [ENCODER:520:DDI B/PHY B][CRTC:151:pipe A] DP link limits: pixel clock \
                      1281580 kHz DSC off max lanes 4 max rate 810000 max pipe_bpp 30 max \
                      link_bpp 30.0000\n[ 5400.000300] archlinux kernel: i915 0000:03:00.0: \
                      [drm:intel_dp_compute_config [i915]] DP lane count 4 clock 810000 bpp \
                      input 18 compressed 0.0000 link rate required 2883555 available 3240000\n";
        let dp2 = stats(&[("DP-2", 1_000_000_000, HDR_DP2)]);
        let events = crate::tty_report::kokewm_log::events(log);
        let mut files = run("s10-144", dp2.clone(), "", "", log);
        files.kernel_log = Some(kernel.to_owned());
        files.drm_debug_log =
            Some("saved 0x0\nset 0x4 read=0x4\nrestored 0x0 read=0x0\n".to_owned());
        let mut report = empty_report("s10-144");
        report.check_s10_row(S10Row::Rate144, &events, &files, &["DP-2"]);
        assert!(report.passed(), "{report}");
        assert!(
            line(&report, "DP-2's pipe bpp and DP link")
                .1
                .contains("pipe 18 bpp")
        );

        files.kernel_log = None;
        files.drm_debug_log = None;
        let mut report = empty_report("s10-144");
        report.check_s10_row(S10Row::Rate144, &[], &files, &["DP-2"]);
        for start in [
            "drm.debug held by its guard",
            "the framebuffer's format",
            "the max bpc property",
            "DP-2's pipe bpp and DP link",
        ] {
            assert!(!line(&report, start).0, "{start}: {report}");
        }
    }

    /// S10's rows of the last build (m5b-plan 7.6): a row passed on another build does not
    /// count, and S10 passes only with every row passed on its last build.
    #[test]
    fn s10_passes_only_with_every_row_on_its_last_build() {
        let rows: Vec<(&str, Option<&str>, bool)> = super::S10_ROWS
            .iter()
            .map(|&r| (r, Some(BUILD), true))
            .collect();
        let (text, passed) = session_summary(&rows);
        assert!(passed, "{text}");
        assert!(
            text.ends_with(&format!("S10: PASS on build {BUILD}\n")),
            "{text}"
        );
        let mut rows = rows;
        rows.push(("s10-check", Some("another-build-of-r"), true));
        let (text, passed) = session_summary(&rows);
        assert!(!passed, "{text}");
        assert!(text.contains("s10-mpv"), "{text}");
    }
}
