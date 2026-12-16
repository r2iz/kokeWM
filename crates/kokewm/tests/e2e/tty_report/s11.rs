// SPDX-License-Identifier: GPL-3.0-or-later
//! What S11's runs check beyond a session's (m6-plan 7.0–7.3; docs/design/m6-s11.md 1.4, 1.5,
//! 2). The first line of an S11 report is what the run ran (7.0): S9's line (the build with its
//! commit, kokewm's and kokectl's sha256, the configuration's, the staged host's build, Smithay's
//! rev and kokeWM's patch) with the staged policy host's sha256, the held packages', the waybar
//! copy's config and style, and the contract's stage the host was welcomed in
//! (`artifacts.txt`, kokewm's log). Then the test client's records (`watch-*.jsonl` from the
//! run's start, and each step's: m6-s11 3) carry the run's build and never the test windows'
//! mark, nor does kokewm's log or `kokectl events`' stream; and each row's numbers (the "数で
//! 決める" column of m6-plan 7.1 and 7.2) as kokeWM's log and the records give them. Every
//! number has its writer in this build (J-3379: the writers are made before S11), so a log
//! without a writer's lines fails the number, naming the line it lacks; what the user saw is
//! the user's form (the "目視" column, four grades). The rows of several runs come together in [`session_summary`] (7.3: one build's
//! rows only).

use koke_ipc::{LineCodec, Value};

use super::clock::RunClock;
use super::device_loss::GPU_RECOVERED;
use super::kokectl_log::{self, KokectlCommand};
use super::kokewm_log::{LogEvent, utc_micros};
use super::run_dir::RunFiles;
use super::s9::{self, S9Artifacts, is_hex};
use super::{KOKEWM_CORE, Report, listed};

pub(crate) mod ui;

/// The rows of m6-plan 7.1 and 7.2 a run is, by what the report checks of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum S11Row {
    /// s11-check: Welcome's stage (the highest kokeWM speaks: 4 since M7's E4), the fonts loaded, kokectl's version, debug ui, output
    /// status and the census answered.
    Check,
    /// s11-taskbar: the toplevel watch saw a window across two outputs, every state of the
    /// array, a minimized window keep its output, and windows closed.
    Taskbar,
    /// s11-ime: the focus changed among the windows (activated); fcitx5's connection bound
    /// the toplevel manager (kokeWM's `a taskbar bound` with the client's comm).
    Ime,
    /// s11-launcher: the session's checks alone (M2's regression is the user's to see).
    Launcher,
    /// s11-workspaces: the activation committed while locked, told active with one `done`
    /// after the unlock; the bundled commit told one `done`; an activation after the give-up
    /// and one after `kokectl policy restart`.
    Workspaces,
    /// s11-outputs: outputs.toml unchanged, a test answered without a modeset, the refused
    /// configuration failed with nothing changed, the answers counted, the loop held at most
    /// 250 ms at the 99th percentile (`held_us`), DP-4 back from its hotplug as the last applied
    /// change left it, each head's adaptive sync as told the VRR applied, the colors wanted
    /// kept by each applied change (`a head as the heads change left it`).
    Outputs,
    /// s11-power: DP-4 off by the outside stays off at a key until the outside lights it; the
    /// idle's off is lit by input; the power watch's modes alternate.
    Power,
    /// s11-events: the unread subscriber lagged and synced again, its lines whole JSON in
    /// order; `kokectl events` streamed on in order without a lag; every window churned.
    Events,
    /// s11-panel: recorded only (12 の 22): whether wf-panel ran.
    Panel,
    /// s11-hygiene: S9's (the census, the desktop's fingerprint).
    Hygiene,
    /// s11-decor: debug ui answered, the frames stop when still, the insets' declaration
    /// configures the windows whose insets change and their revisions settle (`ui`).
    Decor,
    /// s11-glass: the frames stop when still, the blur's watch recorded, no round trip in an
    /// atomic change, the state changes' configures, the title changes' notices, an opaque
    /// window's glass the frame alone, the default stage after the give-up (`ui`).
    Glass,
    /// s11-policy: requests answered by FloatingPolicy while the host hung, the give-up, the
    /// UI tree unchanged while the host is away, the copy's now stage before the host at
    /// kokeWM's start (`ui`).
    Policy,
    /// s11-edges: the losses rebuilt, the watches bound to the end and told the hotplug, the
    /// unplugged output's windows on another meanwhile, one GPU device in the last census, the
    /// configurations cancelled and failed counted, the decorations' text rasters up again
    /// after each loss.
    Edges,
    /// s11-cursor: the cursor on its plane in output status, the reload sent no image again
    /// (`policy.images` of the censuses around it), a replacement composited on the outputs
    /// it is on alone (`the output's cursor path changed`), the metadata mode's frames the
    /// plain cursor's (the test client's `cursor-*.jsonl`).
    Cursor,
    /// s11-screenshot (S11-2): every portal call of the runbook answered once (the one stopped by
    /// Ctrl+C not at all), the pictures with one, each pick a color (one on DP-2 switched to
    /// HDR), the call the lock interrupted cancelled; each picture's size as m6-plan 3 の 56
    /// makes it and the HDR pick's SDR value (kokeWM's lines of the pictures answered and the
    /// colors picked).
    Screenshot,
    /// s11-indicator: the capture's start and end in the events, no indicator pixel in the
    /// recording.
    Indicator,
    /// s11-daily: the session's checks alone.
    Daily,
}

/// The mark the test windows' titles carry (tty-run.sh's S11_TITLE): no record, no line of
/// kokewm's log and no line of `kokectl events` may hold it (m6-plan 2.1 の 14).
const TITLE_MARK: &str = "S11-TITLE";
/// kokeWM's INFO of each `--run` command it starts, with the command as tty-run.sh wrote it:
/// a test window's holds the mark as the script asks the title (`--title`), not as kokeWM read
/// it, so its lines are not searched for the mark.
const STARTED_CLIENT: &str = " kokewm_core::app::launch: started client ";
/// The records of the test client's watches, from the run's start to its end.
const WATCHES: [&str; 4] = [
    "watch-toplevels.jsonl",
    "watch-workspaces.jsonl",
    "watch-outputs.jsonl",
    "watch-power.jsonl",
];
/// The event each watch's bind is told, in the order of [`WATCHES`]: the toplevels' and the
/// workspaces' `done` after their first state, the heads' `done` (the serial), the power
/// control's `mode` (CP-M6-R R4-1: a watch whose bind failed records its build line alone).
const BOUND: [&str; 4] = ["done", "done", "done", "mode"];
/// The S11 runs that open no window (spec_s11): their toplevel watch is told nothing.
const WINDOWLESS_RUNS: [&str; 1] = ["s11-hygiene"];
/// The ends of a watch the client records as asked: its time up, its input ended, SIGTERM
/// (kokeWM's exit).
const CLEAN_ENDS: [&str; 3] = ["time", "done", "term"];
/// The S11 runs whose steps pull [`UNPLUGGED`]'s cable (s11-outputs' plug and replug,
/// s11-edges' unplug): the power control's watch ends `failed` there (J-5035).
const UNPLUG_RUNS: [&str; 2] = ["s11-outputs", "s11-edges"];

/// What the run's helper (its copy `s11.sh`) holds once it keeps each watch's exit code
/// (CP-M6-R R4-1: `watch-NAME.exit`).
const HELPER_KEEPS_ENDS: &str = "watch-$name.exit";

/// Whether the run's helper and client record the ends (the watches' `ended` records and
/// exit codes, the subscriber's `ended`): told by the run's copy of its helper, not by the
/// ends themselves, so that a recording of this tree whose ends all went missing (the clients
/// and their shells KILLed) is not taken for the frozen acceptance tree's.
fn ends_kept(files: &RunFiles) -> bool {
    files
        .s11
        .helper
        .as_deref()
        .is_some_and(|helper| helper.contains(HELPER_KEEPS_ENDS))
}

/// How a watch of the test client ended, as its record's `ended` line and the helper's
/// `watch-*.exit` say it (CP-M6-R R4-1).
#[derive(Clone, Debug, Default, PartialEq)]
struct WatchEnd {
    /// The `how` of its `ended` record and the record's `t`, if it has one.
    how: Option<(String, i128)>,
    /// The client's exit code, if `watch-*.exit` is there (`?` if it is no number).
    exit: Option<String>,
}

impl WatchEnd {
    /// Each watch's end in the run, `None` for a watch with neither an `ended` record nor an
    /// exit code.
    fn of_run(files: &RunFiles) -> Vec<(&'static str, Option<Self>)> {
        WATCHES
            .iter()
            .map(|&watch| {
                let how = lines_of(files, watch)
                    .iter()
                    .rfind(|r| text_of(r, "event") == Some("ended"))
                    .map(|r| (text_of(r, "how").unwrap_or("?").to_owned(), t_of(r)));
                let exit = named(files, &watch.replace(".jsonl", ".exit")).map(|t| {
                    t.trim()
                        .parse::<i32>()
                        .map_or("?".to_owned(), |c| c.to_string())
                });
                let end = (how.is_some() || exit.is_some()).then_some(Self { how, exit });
                (watch, end)
            })
            .collect()
    }

    /// Why the end of `watch` in the run `run` is not a clean one, if it is not.
    fn clean(&self, watch: &str, run: &str) -> Option<String> {
        let failed_power = watch == WATCHES[3] && UNPLUG_RUNS.contains(&run);
        match (&self.how, self.exit.as_deref()) {
            (None, _) => Some(format!("no ended record ({})", self.exit_said())),
            (_, None) => Some(format!("{}, no exit code (watch-*.exit)", self.how_said())),
            (Some((how, _)), Some("0")) if CLEAN_ENDS.contains(&how.as_str()) => None,
            (Some((how, _)), Some("2")) if how == "failed" && failed_power => None,
            _ => Some(self.said()),
        }
    }

    fn how_said(&self) -> String {
        self.how
            .as_ref()
            .map_or("no ended record".to_owned(), |(how, _)| {
                format!("ended {how}")
            })
    }

    fn exit_said(&self) -> String {
        self.exit
            .as_deref()
            .map_or("no exit code".to_owned(), |c| format!("exit {c}"))
    }

    fn said(&self) -> String {
        format!("{}, {}", self.how_said(), self.exit_said())
    }
}

/// The windows s11-events churns (tty-run.sh's S11_CHURN_COUNT).
const CHURN_COUNT: u64 = 4000;
/// The longest the loop may be held by an output configuration's turn at the 99th
/// percentile before the asynchronous turn is asked for (m6-plan 5 章の W7; CP-M6-0 P2-22).
const HELD_P99_LIMIT_US: u64 = 250_000;
/// The stats lines a head may write while the user keeps still (a frame in flight).
const STILL_FRAMES: usize = 2;
/// The losses s11-edges injects by hand at least.
pub(crate) const EDGES_LOSSES: usize = 3;
/// The portal's calls of s11-screenshot by the runbook's names (`sh s11.sh portal shot area`,
/// …): the three pictures, the pick, the one the lock interrupts and the one stopped by Ctrl+C.
const PORTAL_CALLS: [&str; 7] = ["area", "window", "screen", "pick", "hdr", "lock", "cancel"];
const PICTURE_CALLS: [&str; 3] = ["area", "window", "screen"];
const PICK_CALL: &str = "pick";
/// The pick made while the helper's `hdr on` drives DP-2 in HDR (`sh s11.sh portal pick hdr`).
const HDR_PICK_CALL: &str = "hdr";
const LOCKED_CALL: &str = "lock";
const CANCELLED_CALL: &str = "cancel";
/// The output the runbook's picks are made on, in SDR and then in HDR.
const PICKED_OUTPUT: &str = "DP-2";
/// kokeWM's INFO of a pick's picture once it is the answer (`app::screenshot::pick`): the
/// pick's id, `width`, `height`, `scale`, `logical` (`WxH`) and `outputs` (`NAME@SCALE,...`).
pub(crate) const PICTURE_ANSWERED: &str = "a pick's picture is answered";
/// kokeWM's INFO of a pick as it starts (`app::screenshot::pick`): its `id` and `kind`
/// (`Screenshot` for a picture's, `Color` for PickColor's).
pub(crate) const PICK_STARTS: &str = "a pick starts";
const SHOT_KIND: &str = "Screenshot";
const COLOR_KIND: &str = "Color";
/// kokeWM's INFO of a color once it is the answer (`app::screenshot::color`): the pick's id,
/// `output`, `hdr` (the output showed HDR when its pixels were read back) and `color`.
pub(crate) const COLOR_PICKED: &str = "a color is picked";
/// How far the HDR pick's channels may be from the SDR pick's, in 8-bit codes (the GPU's one
/// code, as the HDR pick's GPU test: `capture_tone::pick_color`).
const SDR_CODES: f64 = 1.0;
/// The output s11-edges' unplug pulls (the runbook's `sh s11.sh unplug`).
const UNPLUGGED: &str = "DP-4";
/// The census kinds of the GPU's caches kept idle for reuse (pool images, staging buffers):
/// what they hold follows the recent use, so s11-edges does not compare them.
const IDLE_CACHES: [&str; 2] = ["gpu.image.pool_idle", "gpu.buffer.staging_idle"];
/// The marks of s11-edges' first steps (its lock, its DPMS, its unplug; its losses are `lost
/// N start`): the census before the edges is taken before the first of them.
const EDGE_MARKS: [&str; 3] = ["lock start", "dpms start", "unplug start"];
/// The workspace state's `active` bit.
const ACTIVE: u64 = 1;
/// kokeWM's INFO of a taskbar's bind, with the global, its version and the client's pid and
/// comm (s11-ime).
pub(crate) const TASKBAR_BOUND: &str = "a taskbar bound";
/// The process name of fcitx5's connection (`/proc/PID/comm`).
const FCITX5: &str = "fcitx5";
/// kokeWM's INFO of each head once a heads change is applied (s11-outputs).
pub(crate) const HEAD_AFTER_CHANGE: &str = "a head as the heads change left it";
/// kokeWM's INFO of a flip that changed a head's VRR (`output`, `value`).
pub(crate) const VRR_APPLIED: &str = "vrr applied";
/// kokeWM's INFO of the decorations' text rasters up again after a rebuild (s11-edges).
pub(crate) const TEXTS_UP_AGAIN: &str =
    "the decorations' text rasters went up again after a device rebuild";
/// kokeWM's INFO of an output's queued frames showing the cursor otherwise (s11-cursor).
pub(crate) const CURSOR_PATH: &str = "the output's cursor path changed";
/// The path of an output that composites a cursor of the policy's replacing the plain one.
const REPLACED: &str = "composited:Decorated";
/// The most outputs a replacing cursor's picture touches at once on S11's row of monitors.
const REPLACED_AT_ONCE: usize = 2;
/// How far a frame of the metadata mode may be from a replacement's stretch on its output
/// and count as one of it, ms (the client reads every 50 ms; a stretch is told at its frame).
const METADATA_SLACK_MS: i128 = 1000;

/// The required rows of S11 on one build (m6-plan 7.1, 7.2, 7.3; s11-panel is a record, the
/// decoration cursor was built: J-4833).
const S11_ROWS: [&str; 17] = [
    "s11-check",
    "s11-taskbar",
    "s11-ime",
    "s11-launcher",
    "s11-workspaces",
    "s11-outputs",
    "s11-power",
    "s11-events",
    "s11-hygiene",
    "s11-decor",
    "s11-glass",
    "s11-policy",
    "s11-edges",
    "s11-cursor",
    "s11-screenshot",
    "s11-indicator",
    "s11-daily",
];

/// The summary of S11 over `runs` in the order they ran, as S9's and S10's: only the rows of
/// the last build count. Its text and whether every required row passed on that build.
pub(crate) fn session_summary(runs: &[(&str, Option<&str>, bool)]) -> (String, bool) {
    s9::rows_summary("S11", "m6-plan 7.3", "s11-", &S11_ROWS, runs)
}

/// What an S11 run ran, as its `artifacts.txt` records it (m6-s11 1.4).
struct S11Artifacts<'a> {
    s9: S9Artifacts<'a>,
    sdk: &'a str,
    policy: &'a str,
    packages: &'a str,
    waybar_config: &'a str,
    waybar_style: &'a str,
}

impl<'a> S11Artifacts<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        Ok(Self {
            s9: S9Artifacts::parse(text)?,
            sdk: s9::field(text, "KokeSdkApi")?,
            policy: s9::field(text, "policy sha256")?,
            packages: s9::field(text, "packages sha256")?,
            waybar_config: s9::field(text, "waybar config sha256")?,
            waybar_style: s9::field(text, "waybar style sha256")?,
        })
    }
}

/// The JSON lines of a record of the test client (each step's run writes `{"build":…}` first),
/// with the builds they name; an error names the first line that is not JSON.
fn records(text: &str) -> Result<(Vec<String>, Vec<Value>), String> {
    let mut codec = LineCodec::default();
    let mut builds = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        codec.push(line.as_bytes());
        codec.push(b"\n");
        let value = codec
            .next_value::<Value>()
            .map_err(|e| format!("not JSON: {line} ({e})"))?
            .ok_or_else(|| format!("not a line: {line}"))?;
        match value.get("build").and_then(Value::as_str) {
            Some(build) => builds.push(build.to_owned()),
            None => lines.push(value),
        }
    }
    Ok((builds, lines))
}

fn text_of<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key).and_then(Value::as_str)
}

fn number_of(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

/// How many lines of an event stream's records `lines` break its seq: each line's is the one
/// before's plus one, and at a lag plus the events it lost too (koke-ipc's `EventStream`).
fn seq_gaps(lines: &[Value]) -> usize {
    let mut gaps = 0;
    let mut last: Option<u64> = None;
    for line in lines {
        let Some(seq) = number_of(line, "seq") else {
            continue;
        };
        let lost = number_of(line, "lagged").unwrap_or(0);
        if last.is_some_and(|last| last.checked_add(1 + lost) != Some(seq)) {
            gaps += 1;
        }
        last = Some(seq);
    }
    gaps
}

/// The records `name` of the run's files with their builds; empty without the file.
fn named<'f>(files: &'f RunFiles, name: &str) -> Option<&'f str> {
    files
        .s11
        .records
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, text)| text.as_str())
}

/// The records of the file `name` without their build lines; none if it is not there or not
/// JSON lines (which [`Report::check_s11_records`] fails).
fn lines_of(files: &RunFiles, name: &str) -> Vec<Value> {
    named(files, name)
        .and_then(|text| records(text).ok())
        .map(|(_, lines)| lines)
        .unwrap_or_default()
}

/// How many state records of the toplevel watch hold `state`.
fn toplevel_states(files: &RunFiles, state: &str) -> usize {
    lines_of(files, WATCHES[0])
        .iter()
        .filter(|r| text_of(r, "event") == Some("state"))
        .filter(|r| {
            r.get("state")
                .and_then(Value::as_array)
                .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
        })
        .count()
}

/// The judgment of kokeWM's line of one picture answered (`call` the portal call it answered):
/// its size and scale as m6-plan 3 の 56 makes them (the largest scale of the outputs under
/// the area; each side the logical one at it, a half rounded down, at least 1; the area's
/// call across two outputs), with its text.
fn picture_size(call: &str, line: &LogEvent<'_>) -> (bool, String) {
    let number = |key| line.field(key).and_then(|v| v.parse::<f64>().ok());
    let logical = line
        .field("logical")
        .and_then(|l| l.split_once('x'))
        .and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?)));
    let outputs: Option<Vec<f64>> = line.field("outputs").and_then(|o| {
        o.split(',')
            .map(|output| output.rsplit_once('@')?.1.parse::<f64>().ok())
            .collect()
    });
    let (Some(width), Some(height), Some(scale), Some((lw, lh)), Some(scales)) = (
        number("width"),
        number("height"),
        number("scale"),
        logical,
        outputs.filter(|s| !s.is_empty()),
    ) else {
        return (false, format!("{call} unreadable"));
    };
    let largest = scales.iter().copied().fold(f64::MIN, f64::max);
    let side = |logical: f64| (logical * largest - 0.5).ceil().max(1.0);
    let (ew, eh) = (side(lw), side(lh));
    let mut text = format!(
        "{call} {width}x{height} at {scale} over {}",
        line.field("outputs").unwrap_or("?")
    );
    let sized = (scale - largest).abs() < 1e-9 && width == ew && height == eh;
    if !sized {
        text += &format!(" (3 の 56: {ew}x{eh} at {largest})");
    }
    let across = call != PICTURE_CALLS[0] || scales.len() >= 2;
    if !across {
        text += " (the area over one output)";
    }
    (sized && across, text)
}

/// A color as kokeWM's log writes it: `[r, g, b]`.
fn parse_color(text: &str) -> Option<[f64; 3]> {
    let channels: Vec<f64> = text
        .strip_prefix('[')?
        .strip_suffix(']')?
        .split(',')
        .map(|c| c.trim().parse().ok())
        .collect::<Option<_>>()?;
    channels.try_into().ok()
}

/// How far colors `a` and `b` (each channel from 0 to 1) are apart, in 8-bit codes: their
/// farthest channel's.
fn codes_apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs() * 255.0)
        .fold(0.0, f64::max)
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

/// The CLOCK_MONOTONIC time (ms) of the first mark that starts with `start`.
fn mark_ms(files: &RunFiles, clock: RunClock, start: &str) -> Option<i128> {
    marks_utc(files.s9.marks.as_deref().unwrap_or(""))
        .into_iter()
        .find(|(_, mark)| mark.starts_with(start))
        .map(|(micros, _)| clock.monotonic_ns_of_micros(micros) / 1_000_000)
}

/// The CLOCK_MONOTONIC times (ms) of kokewm's lines that say `message`.
fn logged_ms(events: &[LogEvent<'_>], clock: RunClock, message: &str) -> Vec<i128> {
    events
        .iter()
        .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(message))
        .filter_map(|e| clock.monotonic_ns(e))
        .map(|ns| ns / 1_000_000)
        .collect()
}

/// The `t` of a record, ms.
fn t_of(record: &Value) -> i128 {
    number_of(record, "t").map_or(i128::MIN, i128::from)
}

/// Whether the workspace watch's `records` told the group of output `name` leave it (its
/// `output_leave`, or the group's `group_removed`), and a group enter it again after.
fn group_replugged(records: &[Value], name: &str) -> (bool, bool) {
    let mut on: std::collections::BTreeSet<u64> = Default::default();
    let mut left_at = None;
    for r in records {
        let group = number_of(r, "group");
        let output = text_of(r, "output");
        match text_of(r, "event") {
            Some("output_enter") if output == Some(name) => {
                if left_at.is_some() {
                    return (true, true);
                }
                on.extend(group);
            }
            Some("output_leave") if output == Some(name) => {
                left_at.get_or_insert(t_of(r));
                on.retain(|g| Some(*g) != group);
            }
            Some("group_removed") if group.is_some_and(|g| on.remove(&g)) => {
                left_at.get_or_insert(t_of(r));
            }
            _ => {}
        }
    }
    (left_at.is_some(), false)
}

/// The windows the toplevel watch's `records` had on [`UNPLUGGED`] at `start` (ms), fixed then,
/// and which of them were on another output alone at some time until `end`: the handles not
/// moved, and how many there were. A window closed before it moved stays counted, not moved
/// (CP-M6-R R4-5: kokeWM dropping a client at the unplug is no move).
fn moved_off(records: &[Value], start: Option<i128>, end: Option<i128>) -> (usize, Vec<u64>) {
    let (Some(start), Some(end)) = (start, end) else {
        return (0, Vec::new());
    };
    let mut outputs: std::collections::BTreeMap<u64, Vec<String>> = Default::default();
    let on_unplugged = |outputs: &std::collections::BTreeMap<u64, Vec<String>>| {
        outputs
            .iter()
            .filter(|(_, on)| on.iter().any(|o| o == UNPLUGGED))
            .map(|(&h, _)| (h, false))
            .collect::<std::collections::BTreeMap<u64, bool>>()
    };
    let mut watched: Option<std::collections::BTreeMap<u64, bool>> = None;
    for r in records {
        let t = t_of(r);
        if t > end {
            break;
        }
        if t >= start && watched.is_none() {
            watched = Some(on_unplugged(&outputs));
        }
        let Some(handle) = number_of(r, "handle") else {
            continue;
        };
        let on = outputs.entry(handle).or_default();
        match text_of(r, "event") {
            Some("output_enter") => on.push(text_of(r, "output").unwrap_or("?").to_owned()),
            Some("output_leave") => {
                let gone = text_of(r, "output").unwrap_or("?");
                on.retain(|o| o != gone);
            }
            Some("closed") => on.clear(),
            _ => {}
        }
        if let Some(moved) = watched.as_mut().and_then(|w| w.get_mut(&handle))
            && !on.is_empty()
            && !on.iter().any(|o| o == UNPLUGGED)
        {
            *moved = true;
        }
    }
    let watched = watched.unwrap_or_else(|| on_unplugged(&outputs));
    let stayed = watched
        .iter()
        .filter(|(_, moved)| !**moved)
        .map(|(&h, _)| h)
        .collect();
    (watched.len(), stayed)
}

/// The subscriber's snapshots after its lags, as its records tell them (CP-M6-R R4-7): each
/// lag is followed by one `sync`, or by `sync_chunk`s from index 0 on, in order, the last one
/// marked `last`, with no other event among them.
#[derive(Debug, Default, PartialEq)]
struct Snapshots {
    /// The lags followed by a whole snapshot.
    whole: usize,
    /// Why a snapshot was not whole, each.
    broken: Vec<String>,
    /// Waiting for a snapshot (or its next chunk) at the end of the records.
    open: Option<String>,
}

/// Where the subscriber's reading stands after a lag.
#[derive(Copy, Clone, Debug, PartialEq)]
enum SnapshotState {
    /// No lag waits for its snapshot.
    Complete,
    /// A lag came; no part of its snapshot yet.
    Waiting,
    /// The chunks of its snapshot up to `next - 1` came.
    Chunks { next: u64 },
}

impl Snapshots {
    fn of(lines: &[Value]) -> Self {
        let mut snapshots = Self::default();
        let mut state = SnapshotState::Complete;
        for r in lines {
            let event = text_of(r, "event");
            let seq = number_of(r, "seq").map_or("?".to_owned(), |s| s.to_string());
            if r.get("lagged").is_some() {
                if state != SnapshotState::Complete {
                    snapshots
                        .broken
                        .push(format!("a lag at seq {seq} before the snapshot"));
                }
                state = SnapshotState::Waiting;
                continue;
            }
            let Some(event) = event.filter(|_| r.get("seq").is_some()) else {
                continue;
            };
            state = match (state, event) {
                (SnapshotState::Complete, _) => SnapshotState::Complete,
                (SnapshotState::Waiting, "sync") => {
                    snapshots.whole += 1;
                    SnapshotState::Complete
                }
                (SnapshotState::Waiting | SnapshotState::Chunks { .. }, "sync_chunk") => {
                    let next = match state {
                        SnapshotState::Chunks { next } => next,
                        _ => 0,
                    };
                    let index = number_of(r, "index");
                    if index != Some(next) {
                        snapshots.broken.push(format!(
                            "chunk {} at seq {seq} where {next} was due",
                            index.map_or("?".to_owned(), |i| i.to_string())
                        ));
                        SnapshotState::Complete
                    } else if r.get("last").and_then(Value::as_bool) == Some(true) {
                        snapshots.whole += 1;
                        SnapshotState::Complete
                    } else {
                        SnapshotState::Chunks { next: next + 1 }
                    }
                }
                (SnapshotState::Waiting, other) => {
                    snapshots
                        .broken
                        .push(format!("{other} at seq {seq} before the snapshot"));
                    SnapshotState::Complete
                }
                (SnapshotState::Chunks { next }, other) => {
                    snapshots
                        .broken
                        .push(format!("{other} at seq {seq} before chunk {next}"));
                    SnapshotState::Complete
                }
            };
        }
        snapshots.open = match state {
            SnapshotState::Complete => None,
            SnapshotState::Waiting => Some("no snapshot after the last lag".to_owned()),
            SnapshotState::Chunks { next } => Some(format!(
                "the last snapshot's chunks end before its last (at {next})"
            )),
        };
        snapshots
    }

    fn whole(&self) -> bool {
        self.broken.is_empty() && self.open.is_none()
    }

    fn said(&self) -> String {
        let mut said = format!("{} whole snapshots", self.whole);
        for why in self.broken.iter().chain(&self.open) {
            said += &format!("; {why}");
        }
        said
    }
}

/// kokeWM's lines of a heads change's outcome, each with how long the whole change held the
/// loop (`held_us`; m6-plan 5 章の W7).
const HEADS_CHANGE_OUTCOMES: [&str; 4] = [
    "the heads changed",
    "the heads change was refused; nothing changed",
    "the heads change was rolled back",
    "the heads change could not be rolled back",
];
/// kokeWM's line of each configuration turn (`held_us`), within a heads change or alone (a
/// hotplug's).
const CONFIGURATION_TURN: &str = "the configuration turn held the loop";

/// How long the configuration changes held the loop (CP-M6-R R4-2): each whole change (a heads
/// change's outcome line, and a turn outside every heads change) and each turn alone, µs.
#[derive(Debug, Default)]
struct HeldLoop {
    whole: Vec<u64>,
    turns: Vec<u64>,
}

impl HeldLoop {
    /// From kokewm's lines: a turn is within a heads change when it was logged inside the
    /// interval the change's outcome line covers (its time less its `held_us`, to its time),
    /// as the change runs its turns before it tells its outcome.
    fn of(events: &[LogEvent<'_>]) -> Self {
        let held = |e: &LogEvent<'_>| e.field("held_us")?.parse::<u64>().ok();
        let changes: Vec<(i64, i64)> = events
            .iter()
            .filter(|e| HEADS_CHANGE_OUTCOMES.iter().any(|m| e.says(m)))
            .filter_map(|e| {
                let (at, us) = (utc_micros(e.time)?, held(e)?);
                Some((at - i64::try_from(us).ok()?, at))
            })
            .collect();
        let mut loop_held = Self {
            whole: events
                .iter()
                .filter(|e| HEADS_CHANGE_OUTCOMES.iter().any(|m| e.says(m)))
                .filter_map(held)
                .collect(),
            turns: Vec::new(),
        };
        for turn in events.iter().filter(|e| e.says(CONFIGURATION_TURN)) {
            let Some(us) = held(turn) else {
                continue;
            };
            loop_held.turns.push(us);
            let at = utc_micros(turn.time);
            let within =
                at.is_some_and(|at| changes.iter().any(|&(from, to)| from <= at && at <= to));
            if !within {
                loop_held.whole.push(us);
            }
        }
        loop_held
    }
}

/// kokeWM's lines saying `message` of the one pick of kind `kind` that started between
/// `start` and `end` (UTC µs; the portal call `name`'s marks), by its id, anywhere after its
/// start in the run's log; why there is no one such pick if there is not.
fn pick_lines<'e, 'a>(
    events: &'e [LogEvent<'a>],
    (start, end): (i64, i64),
    name: &str,
    message: &str,
    kind: &str,
) -> Result<Vec<&'e LogEvent<'a>>, String> {
    let starts: Vec<(usize, &LogEvent<'a>)> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.logged_in(KOKEWM_CORE) && e.says(PICK_STARTS))
        .filter(|(_, e)| e.micros().is_some_and(|t| start <= t && t <= end))
        .collect();
    let [(at, pick)] = starts[..] else {
        return Err(match starts.len() {
            0 => format!("{name} no pick started"),
            n => format!("{name} {n} picks started"),
        });
    };
    if pick.field("kind") != Some(kind) {
        return Err(format!(
            "{name} a pick of kind {}",
            pick.field("kind").unwrap_or("?")
        ));
    }
    let id = pick.field("id");
    Ok(events[at + 1..]
        .iter()
        .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(message) && e.field("id") == id)
        .collect())
}

/// The 99th percentile of `values` (the nearest rank), or `None` without one.
fn p99(values: &mut [u64]) -> Option<u64> {
    values.sort_unstable();
    let rank = (values.len() * 99).div_ceil(100);
    values.get(rank.checked_sub(1)?).copied()
}

/// A head of the output watch, as its records told it last.
#[derive(Clone, Debug, Default, PartialEq)]
struct WatchedHead {
    name: Option<String>,
    /// `WxH@mHz`, as kokeWM's lines write a mode.
    mode: Option<String>,
    scale: Option<f64>,
    adaptive_sync: bool,
    finished: bool,
}

/// The heads the output watch's records told (`watch-outputs.jsonl`), in the order they came,
/// with when each finished.
#[derive(Debug, Default)]
struct OutputWatch {
    heads: Vec<(u64, WatchedHead, Option<i128>)>,
}

impl OutputWatch {
    fn of(records: &[Value]) -> Self {
        let mut watch = Self::default();
        let mut sizes: std::collections::BTreeMap<u64, (u64, u64)> = Default::default();
        let mut refreshes: std::collections::BTreeMap<u64, u64> = Default::default();
        for r in records {
            let head = number_of(r, "head");
            match text_of(r, "event") {
                Some("head") => {
                    if let Some(h) = head {
                        watch.heads.push((h, WatchedHead::default(), None));
                    }
                }
                Some("mode_size") => {
                    if let (Some(m), Some(size)) = (
                        number_of(r, "mode"),
                        r.get("size").and_then(Value::as_array),
                    ) && let [w, h] = &size[..]
                    {
                        sizes.insert(m, (w.as_u64().unwrap_or(0), h.as_u64().unwrap_or(0)));
                    }
                }
                Some("mode_refresh") => {
                    if let (Some(m), Some(refresh)) =
                        (number_of(r, "mode"), number_of(r, "refresh"))
                    {
                        refreshes.insert(m, refresh);
                    }
                }
                Some(event) => {
                    let Some(h) = head.and_then(|h| watch.live(h)) else {
                        continue;
                    };
                    match event {
                        "name" => h.1.name = text_of(r, "name").map(str::to_owned),
                        "scale" => h.1.scale = r.get("scale").and_then(Value::as_f64),
                        "adaptive_sync" => {
                            h.1.adaptive_sync = r
                                .get("adaptive_sync")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                        }
                        "current_mode" => {
                            h.1.mode = number_of(r, "mode").and_then(|m| {
                                let (w, ht) = sizes.get(&m)?;
                                Some(format!("{w}x{ht}@{}", refreshes.get(&m)?))
                            });
                        }
                        "head_finished" => {
                            h.1.finished = true;
                            h.2 = Some(t_of(r));
                        }
                        _ => {}
                    }
                }
                None => {}
            }
        }
        watch
    }

    /// The head of id `head` not finished, the latest of that id.
    fn live(&mut self, head: u64) -> Option<&mut (u64, WatchedHead, Option<i128>)> {
        self.heads
            .iter_mut()
            .rev()
            .find(|(h, told, _)| *h == head && !told.finished)
    }

    /// When the head named `name` finished first (ms), and the head of that name told after
    /// it, as told last.
    fn replugged(&self, name: &str) -> Option<(i128, WatchedHead)> {
        let at = self
            .heads
            .iter()
            .position(|(_, h, gone)| h.name.as_deref() == Some(name) && gone.is_some())?;
        let gone = self.heads[at].2?;
        let back = self.heads[at + 1..]
            .iter()
            .find(|(_, h, _)| h.name.as_deref() == Some(name))?;
        Some((gone, back.1.clone()))
    }

    /// The adaptive sync told last of each head connected at the end, by name.
    fn adaptive_sync_now(&self) -> Vec<(String, bool)> {
        self.heads
            .iter()
            .filter(|(_, h, _)| !h.finished)
            .filter_map(|(_, h, _)| Some((h.name.clone()?, h.adaptive_sync)))
            .collect()
    }
}

impl Report {
    /// The artifacts of an S11 run (m6-plan 7.0; m6-s11 1.4), its report's first line: S9's,
    /// with the SDK API, the staged policy host, the held packages, the waybar copy and the
    /// contract's stage Welcome chose (kokewm's `a policy host was welcomed` lines).
    pub(super) fn check_s11_artifacts(&mut self, files: &RunFiles, events: &[LogEvent<'_>]) {
        let text = "artifacts (m6-plan 7.0): ";
        let Some(record) = &files.run_artifacts else {
            return self.require(false, format!("{text}no artifacts.txt"));
        };
        let record = match S11Artifacts::parse(record) {
            Ok(record) => record,
            Err(e) => return self.require(false, format!("{text}{e}")),
        };
        let (mut line, mut problems) = s9::artifacts_line(&record.s9, files);
        for (what, sha) in [
            ("the staged policy host", record.policy),
            ("the held packages", record.packages),
            ("the waybar copy's config", record.waybar_config),
            ("the waybar copy's style", record.waybar_style),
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
        line = line.replacen("artifacts (m5a-plan 7.0): ", text, 1);
        line += &format!(
            " policy={} packages={} waybar config={} style={} KokeSdkApi={} welcomed in stage {}",
            record.policy,
            record.packages,
            record.waybar_config,
            record.waybar_style,
            record.sdk,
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

    /// The test client's records and kokeWM's lines of every S11 run: each watch recorded with
    /// this build's client, bound (the events its bind is told: [`BOUND`]) and ended cleanly
    /// (its `ended` record and exit code: [`WatchEnd`]), every record and `kokectl events`'
    /// stream whole JSON, and no record, stream or log line holding the test windows' mark.
    pub(super) fn check_s11_records(&mut self, files: &RunFiles) {
        let build = files.build.as_deref().unwrap_or("unknown");
        self.check_s11_watches_bound(files);
        for watch in WATCHES {
            let said = match named(files, watch).map(records) {
                None => Err("none".to_owned()),
                Some(Err(e)) => Err(e),
                Some(Ok((builds, _))) if builds.is_empty() => Err("no build line".to_owned()),
                Some(Ok((builds, lines))) if builds.iter().all(|b| b == build) => {
                    Ok(format!("this build's, {} records", lines.len()))
                }
                Some(Ok((builds, _))) => {
                    Err(format!("of the client's build {}", builds.join(", ")))
                }
            };
            let passed = said.is_ok();
            self.require(
                passed,
                format!("the test client's {watch}: {}", said.unwrap_or_else(|e| e)),
            );
        }
        for (name, text) in &files.s11.records {
            if !WATCHES.contains(&name.as_str())
                && name.ends_with(".jsonl")
                && name != "events.jsonl"
                && let Err(e) = records(text)
            {
                self.require(false, format!("{name}: {e}"));
            }
        }
        let mut marked: Vec<String> = files
            .s11
            .records
            .iter()
            .filter(|(_, text)| text.contains(TITLE_MARK))
            .map(|(name, _)| name.clone())
            .collect();
        let log_marked = files.kokewm_log.as_deref().is_some_and(|log| {
            log.lines()
                .filter(|l| !l.contains(STARTED_CLIENT))
                .any(|l| l.contains(TITLE_MARK))
        });
        if log_marked {
            marked.push("kokewm.log".to_owned());
        }
        self.require(
            marked.is_empty(),
            format!(
                "no record, stream or log line holds the test windows' mark {TITLE_MARK} (2.1 の \
                 14): {}",
                if marked.is_empty() {
                    "none".to_owned()
                } else {
                    marked.join(", ")
                }
            ),
        );
    }

    /// Each watch bound (CP-M6-R R4-1): the events its bind is told ([`BOUND`]; the toplevels'
    /// `done` not asked of a run that opens no window), and its end clean ([`WatchEnd`]); in a
    /// recording without the ends (the frozen acceptance tree's: no `ended` record, no
    /// `watch-*.exit`) the ends are noted as not checked.
    fn check_s11_watches_bound(&mut self, files: &RunFiles) {
        for (watch, wanted) in WATCHES.iter().zip(BOUND) {
            let lines = lines_of(files, watch);
            let windowless = *watch == WATCHES[0] && WINDOWLESS_RUNS.contains(&files.run.as_str());
            let told = lines.iter().any(|r| text_of(r, "event") == Some(wanted));
            self.require(
                told || windowless,
                format!(
                    "the test client's {watch} bound (its {wanted} told): {}",
                    if told {
                        "so".to_owned()
                    } else if windowless {
                        format!("not asked ({} opens no window)", files.run)
                    } else {
                        format!("no {wanted} in {} records", lines.len())
                    }
                ),
            );
        }
        let ends = WatchEnd::of_run(files);
        if ends.iter().all(|(_, end)| end.is_none()) {
            if ends_kept(files) {
                return self.require(
                    false,
                    "the watches' ends: none recorded, though the run's helper (s11.sh) keeps \
                     them (watch-*.exit)"
                        .to_owned(),
                );
            }
            return self.note(
                "the watches' ends not checked: a recording without the watches' ends (no \
                 `ended` record, no watch-*.exit: a client and helper before CP-M6-R, as the \
                 frozen acceptance tree's)"
                    .to_owned(),
            );
        }
        for (watch, end) in ends {
            let end = end.unwrap_or_default();
            let failed = end.clean(watch, &files.run);
            self.require(
                failed.is_none(),
                format!(
                    "the test client's {watch} ended cleanly (an ended record of time, done or \
                     term, exit 0; the power control's failed with exit 2 in the runs that pull \
                     DP-4's cable alone, s11-outputs and s11-edges, J-5035): {}",
                    failed.unwrap_or_else(|| end.said())
                ),
            );
        }
    }

    /// The checks of the S11 row `row` (m6-plan 7.1, 7.2; m6-s11 2): from kokewm's `events`
    /// and the run's files.
    pub(super) fn check_s11_row(&mut self, row: S11Row, events: &[LogEvent<'_>], files: &RunFiles) {
        if row == S11Row::Hygiene {
            return self.check_s9_row(s9::S9Row::Hygiene, events, files, &[]);
        }
        let commands = files
            .kokectl_log
            .as_deref()
            .map(kokectl_log::commands)
            .unwrap_or_default();
        let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref());
        match row {
            S11Row::Check => self.check_s11_check(events, &commands),
            S11Row::Taskbar => self.check_s11_taskbar(files),
            S11Row::Ime => {
                let activated = toplevel_states(files, "activated");
                self.require(
                    activated >= 3,
                    format!(
                        "the focus changed among the windows (activated told {activated} times)"
                    ),
                );
                self.check_s11_ime_bind(events);
            }
            S11Row::Launcher | S11Row::Daily => {}
            S11Row::Workspaces => match clock {
                Ok(clock) => self.check_s11_workspaces(events, files, &commands, clock),
                Err(e) => self.require(false, format!("the run's clock: {e}")),
            },
            S11Row::Outputs => self.check_s11_outputs(events, files),
            S11Row::Power => self.check_s11_power(events, files),
            S11Row::Events => self.check_s11_events(files),
            S11Row::Panel => {
                let marks = files.s9.marks.as_deref().unwrap_or("");
                let ran = marks.contains("panel start");
                self.note(format!(
                    "wf-panel (recorded only, 12 の 22): {}",
                    if ran {
                        "ran (wf-panel.log)"
                    } else {
                        "NOT_RUN (not installed, or not started)"
                    }
                ));
            }
            S11Row::Hygiene => unreachable!("checked above"),
            S11Row::Decor => {
                self.check_debug_ui(&commands, files);
                self.check_still(files, clock.clone());
                match clock {
                    Ok(clock) => self.check_s11_decor_settles(events, files, clock),
                    Err(e) => self.require(false, format!("the run's clock: {e}")),
                }
            }
            S11Row::Glass => {
                self.check_still(files, clock.clone());
                let effects = files
                    .s11
                    .records
                    .iter()
                    .find(|(n, _)| n == "effects.txt")
                    .map_or("", |(_, t)| t.as_str());
                self.require(
                    effects.lines().any(|l| l.contains("blur")),
                    format!(
                        "the blur's watch recorded (effects.txt, kokectl effects status): {} lines",
                        effects.lines().count()
                    ),
                );
                for line in effects.lines().filter(|l| l.contains("blur")) {
                    self.note(format!("effects status: {line}"));
                }
                match clock {
                    Ok(clock) => self.check_s11_glass_numbers(events, files, clock),
                    Err(e) => self.require(false, format!("the run's clock: {e}")),
                }
            }
            S11Row::Policy => {
                self.check_s11_policy(events, files);
                match clock {
                    Ok(clock) => self.check_s11_policy_numbers(events, files, clock),
                    Err(e) => self.require(false, format!("the run's clock: {e}")),
                }
            }
            S11Row::Edges => self.check_s11_edges(events, files, &commands),
            S11Row::Cursor => self.check_s11_cursor(events, &commands, files),
            S11Row::Screenshot => self.check_s11_portal(events, files),
            S11Row::Indicator => self.check_s11_indicator(files),
        }
    }

    fn check_s11_check(&mut self, events: &[LogEvent<'_>], commands: &[KokectlCommand]) {
        let stage = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("a policy host was welcomed"))
            .filter_map(|e| e.field("version"))
            .next_back();
        let ours = koke_policy::session::PROTOCOL_VERSIONS;
        let highest = ours.highest().to_string();
        self.require(
            stage == Some(highest.as_str()),
            format!(
                "Welcome chose stage {highest} (kokeWM [{}, {}]): {}",
                ours.lowest(),
                ours.highest(),
                stage.unwrap_or("no host welcomed")
            ),
        );
        let fonts = events
            .iter()
            .filter(|e| e.says("fonts loaded"))
            .filter_map(|e| e.field("faces")?.parse::<u64>().ok())
            .next_back();
        self.require(
            fonts.is_some_and(|faces| faces > 0),
            format!(
                "the fonts loaded: {}",
                fonts.map_or("no line".to_owned(), |f| format!("{f} faces"))
            ),
        );
        for asked in ["version", "debug ui", "output status", "debug census"] {
            let answered = commands
                .iter()
                .any(|c| c.args == asked && c.exit == Some(0));
            self.require(answered, format!("kokectl {asked} answered: {answered}"));
        }
    }

    fn check_s11_taskbar(&mut self, files: &RunFiles) {
        // Each handle as its last `done` left it (CP-M6-R R4-6): the protocol's events of a
        // handle take effect together at its `done`, so its outputs and states are judged there.
        #[derive(Default)]
        struct Handle {
            outputs: std::collections::BTreeSet<String>,
            minimized: bool,
        }
        let records = lines_of(files, WATCHES[0]);
        let mut handles: std::collections::BTreeMap<u64, Handle> = Default::default();
        let mut across = 0;
        let mut minimized_away = 0;
        let mut states: Vec<String> = Vec::new();
        let mut closed = 0;
        for r in &records {
            let Some(handle) = number_of(r, "handle") else {
                continue;
            };
            let h = handles.entry(handle).or_default();
            match text_of(r, "event") {
                Some("output_enter") => {
                    let output = text_of(r, "output").unwrap_or("?").to_owned();
                    if h.outputs.insert(output) && h.outputs.len() >= 2 {
                        across += 1;
                    }
                }
                Some("output_leave") => {
                    h.outputs.remove(text_of(r, "output").unwrap_or("?"));
                }
                Some("state") => {
                    let now: Vec<&str> = r
                        .get("state")
                        .and_then(Value::as_array)
                        .map(|s| s.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default();
                    h.minimized = now.contains(&"minimized");
                    for state in now {
                        if !states.iter().any(|s| s == state) {
                            states.push(state.to_owned());
                        }
                    }
                }
                Some("done") => {
                    if h.minimized && h.outputs.is_empty() {
                        minimized_away += 1;
                    }
                }
                Some("closed") => {
                    closed += 1;
                    handles.remove(&handle);
                }
                _ => {}
            }
        }
        self.require(
            across > 0,
            format!("a window's outputs followed the drag, both while across: {across} times"),
        );
        let missing: Vec<&str> = ["maximized", "fullscreen", "minimized", "activated"]
            .into_iter()
            .filter(|s| !states.iter().any(|t| t == s))
            .collect();
        self.require(
            missing.is_empty(),
            format!(
                "the state array as asked (maximized, fullscreen, minimized, activated): {}",
                if missing.is_empty() {
                    "each told".to_owned()
                } else {
                    format!("never told {}", missing.join(", "))
                }
            ),
        );
        self.require(
            minimized_away == 0,
            format!("a minimized window stays on its output: {minimized_away} told on none"),
        );
        self.require(closed > 0, format!("windows closed: {closed}"));
    }

    fn check_s11_workspaces(
        &mut self,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        commands: &[KokectlCommand],
        clock: RunClock,
    ) {
        let locked = logged_ms(events, clock, "session locked");
        let unlocked = logged_ms(events, clock, "session unlocked");
        let lines = lines_of(files, "activate.jsonl");
        let Some((position, committed)) = lines
            .iter()
            .enumerate()
            .find(|(_, r)| text_of(r, "event") == Some("committed"))
        else {
            return self.require(
                false,
                "the activation committed (activate.jsonl): no".to_owned(),
            );
        };
        let target = committed
            .get("workspaces")
            .and_then(Value::as_array)
            .and_then(|w| w.first())
            .and_then(Value::as_u64);
        let at = t_of(committed);
        let lock = locked.iter().copied().filter(|&l| l <= at).max();
        let unlock = unlocked.iter().copied().filter(|&u| u >= at).min();
        self.require(
            lock.is_some() && unlock.is_some(),
            format!(
                "the activation committed while the session was locked: {}",
                match (lock, unlock) {
                    (Some(l), Some(u)) => format!(
                        "{} ms after the lock, {} ms before the unlock",
                        at - l,
                        u - at
                    ),
                    _ => "no lock around its commit".to_owned(),
                }
            ),
        );
        // What came after the commit, by the records' order (their `t` is whole ms).
        let after: Vec<&Value> = lines[position + 1..].iter().collect();
        let early_done = after
            .iter()
            .filter(|r| text_of(r, "event") == Some("done"))
            .filter(|r| unlock.is_none_or(|u| t_of(r) < u))
            .count();
        let active_after = after.iter().any(|r| {
            text_of(r, "event") == Some("state")
                && number_of(r, "workspace") == target
                && number_of(r, "state").is_some_and(|s| s & ACTIVE != 0)
                && unlock.is_some_and(|u| t_of(r) >= u)
        });
        let dones_after = after
            .iter()
            .filter(|r| text_of(r, "event") == Some("done"))
            .filter(|r| unlock.is_some_and(|u| t_of(r) >= u))
            .count();
        self.require(
            early_done == 0 && active_after && dones_after == 1,
            format!(
                "after the unlock, the workspace active with one done: dones while locked \
                 {early_done}, active after {active_after}, dones after {dones_after}"
            ),
        );
        // The bundle commits with `--after 0`: its commit, state and done come in one ms, so
        // the done is the one after the commit's line (CP-M6-R R4-3).
        let bundle = lines_of(files, "bundle.jsonl");
        let commits: Vec<usize> = bundle
            .iter()
            .enumerate()
            .filter(|(_, r)| text_of(r, "event") == Some("committed"))
            .map(|(i, _)| i)
            .collect();
        let bundle_dones = commits.first().map_or(0, |&at| {
            bundle[at + 1..]
                .iter()
                .filter(|r| text_of(r, "event") == Some("done"))
                .count()
        });
        self.require(
            commits.len() == 1 && bundle_dones == 1,
            format!(
                "the two outputs' bundled commit told one done: {bundle_dones}{}",
                match commits.len() {
                    1 => String::new(),
                    0 => " (no commit)".to_owned(),
                    n => format!(" ({n} commits)"),
                }
            ),
        );
        let giveup = mark_ms(files, clock, "giveup end");
        let watch = lines_of(files, WATCHES[1]);
        let after_giveup = giveup.is_some_and(|g| {
            watch.iter().any(|r| {
                t_of(r) > g
                    && text_of(r, "event") == Some("state")
                    && number_of(r, "state").is_some_and(|s| s & ACTIVE != 0)
            })
        });
        self.require(
            after_giveup,
            format!("a workspace activated after the give-up (the bar's click): {after_giveup}"),
        );
        let restart = commands
            .iter()
            .rev()
            .find(|c| c.args == "policy restart" && c.exit == Some(0))
            .and_then(|c| utc_micros(&c.time))
            .map(|micros| clock.monotonic_ns_of_micros(micros) / 1_000_000);
        let welcomed = restart.and_then(|r| {
            logged_ms(events, clock, "a policy host was welcomed")
                .into_iter()
                .find(|&w| w >= r)
        });
        let after_restart = restart.is_some_and(|at| {
            watch.iter().any(|r| {
                t_of(r) > at
                    && text_of(r, "event") == Some("state")
                    && number_of(r, "state").is_some_and(|s| s & ACTIVE != 0)
            })
        });
        self.require(
            after_restart,
            format!(
                "a workspace activated after kokectl policy restart (the bar's click again): \
                 {}",
                match (restart, welcomed) {
                    (None, _) => "no kokectl policy restart answered".to_owned(),
                    (Some(_), w) =>
                        format!("{after_restart}, the host welcomed again {}", w.is_some()),
                }
            ),
        );
    }

    fn check_s11_outputs(&mut self, events: &[LogEvent<'_>], files: &RunFiles) {
        let sha = |name: &str| {
            files
                .s11
                .records
                .iter()
                .find(|(n, _)| n == name)
                .and_then(|(_, t)| t.lines().next())
                .map(str::to_owned)
        };
        let (before, after) = (sha("outputs-before.txt"), sha("outputs-after.txt"));
        self.require(
            before.is_some() && before == after,
            format!(
                "outputs.toml unchanged by the outside tools: {}",
                match (&before, &after) {
                    (Some(b), Some(a)) if b == a => "the same sha256".to_owned(),
                    (Some(_), Some(_)) => "changed".to_owned(),
                    _ => "not recorded (sh s11.sh outputs before, after)".to_owned(),
                }
            ),
        );
        let answers: Vec<(&str, &str)> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("an output configuration was answered"))
            .filter_map(|e| Some((e.field("kind")?, e.field("answer")?)))
            .collect();
        let count = |kind: &str, answer: &str| {
            answers
                .iter()
                .filter(|(k, a)| *k == kind && *a == answer)
                .count()
        };
        self.note(format!(
            "configurations answered: apply succeeded {}, failed {}, cancelled {}; test succeeded \
             {}, failed {}",
            count("Apply", "Succeeded"),
            count("Apply", "Failed"),
            count("Apply", "Cancelled"),
            count("Test", "Succeeded"),
            count("Test", "Failed")
        ));
        self.require(
            count("Test", "Succeeded") > 0,
            format!(
                "wlr-randr --dryrun answered without a modeset (a test): {}",
                count("Test", "Succeeded")
            ),
        );
        let refused = events
            .iter()
            .any(|e| e.says("the heads change was refused; nothing changed"));
        self.require(
            refused && count("Apply", "Failed") > 0,
            format!(
                "the refused configuration (DP-2's fastest mode in HDR) failed and changed \
                 nothing: refused {refused}, failed {}",
                count("Apply", "Failed")
            ),
        );
        let held = HeldLoop::of(events);
        let (mut whole, mut turns) = (held.whole, held.turns);
        let (n, p) = (whole.len(), p99(&mut whole));
        let ms = |p: Option<u64>| {
            p.map_or("none".to_owned(), |p| {
                format!("{:.1} ms", p as f64 / 1000.0)
            })
        };
        self.require(
            p.is_some_and(|p| p <= HELD_P99_LIMIT_US),
            format!(
                "the loop held by a configuration change, p99 at most {} ms (the whole change's \
                 held_us: each heads change's outcome, and each turn outside one; {n} changes): \
                 {}",
                HELD_P99_LIMIT_US / 1000,
                ms(p)
            ),
        );
        let n = turns.len();
        self.note(format!(
            "the configuration turns alone (held_us of each turn, within a heads change or not; \
             {n} turns): p99 {}",
            ms(p99(&mut turns))
        ));
        let watch = lines_of(files, WATCHES[2]);
        let serials = watch
            .iter()
            .filter(|r| text_of(r, "event") == Some("done"))
            .count();
        let finished = watch
            .iter()
            .filter(|r| text_of(r, "event") == Some("head_finished"))
            .count();
        self.note(format!(
            "the output watch: {serials} serials, {finished} heads finished (DP-4's hotplug)"
        ));
        self.check_s11_heads_after_changes(events, files);
    }

    fn check_s11_power(&mut self, events: &[LogEvent<'_>], files: &RunFiles) {
        let asks: Vec<(&str, &str, &str)> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says("the output's power is asked"))
            .filter_map(|e| {
                Some((
                    e.field("connector")?,
                    e.field("reason")?.trim_matches('"'),
                    e.field("power")?,
                ))
            })
            .collect();
        let external_off = asks
            .iter()
            .position(|&(c, r, p)| c == "DP-4" && r == "external" && p.eq_ignore_ascii_case("off"));
        let lit_by_input = external_off.is_some_and(|i| {
            asks[i + 1..]
                .iter()
                .take_while(|&&(c, r, _)| !(c == "DP-4" && r != "input"))
                .any(|&(c, r, p)| c == "DP-4" && r == "input" && p.eq_ignore_ascii_case("on"))
        });
        self.require(
            external_off.is_some() && !lit_by_input,
            format!(
                "DP-4 off by the outside is not lit by input (12 の 10): off {}, lit by input \
                 {lit_by_input}",
                external_off.is_some()
            ),
        );
        let idle_off = asks
            .iter()
            .position(|&(_, r, p)| r == "idle" && p.eq_ignore_ascii_case("off"));
        let idle_lit = idle_off.is_some_and(|i| {
            asks[i..]
                .iter()
                .any(|&(c, r, p)| c != "DP-4" && r == "input" && p.eq_ignore_ascii_case("on"))
        });
        self.require(
            idle_off.is_some() && idle_lit,
            format!(
                "the idle's off is lit by input: idle off {}, lit {idle_lit}",
                idle_off.is_some()
            ),
        );
        let modes: Vec<String> = lines_of(files, WATCHES[3])
            .iter()
            .filter(|r| text_of(r, "event") == Some("mode"))
            .filter_map(|r| text_of(r, "mode").map(str::to_owned))
            .collect();
        let repeated = modes.windows(2).filter(|w| w[0] == w[1]).count();
        self.require(
            modes.len() >= 3 && repeated == 0,
            format!(
                "DP-4's power watch: modes in turn ({}), none told twice in a row: {repeated}",
                modes.join(" ")
            ),
        );
    }

    fn check_s11_events(&mut self, files: &RunFiles) {
        let subscriber = named(files, "subscriber.jsonl").map(records);
        let lines = match subscriber {
            Some(Ok((_, lines))) => lines,
            Some(Err(e)) => return self.require(false, format!("subscriber.jsonl: {e}")),
            None => return self.require(false, "subscriber.jsonl: none".to_owned()),
        };
        let invalid = lines.iter().filter(|r| r.get("invalid").is_some()).count();
        let seqs: Vec<u64> = lines.iter().filter_map(|r| number_of(r, "seq")).collect();
        let gaps = seq_gaps(&lines);
        let lagged = lines.iter().filter(|r| r.get("lagged").is_some()).count();
        let snapshots = Snapshots::of(&lines);
        let bytes: u64 = lines.iter().filter_map(|r| number_of(r, "bytes")).sum();
        self.require(
            lagged > 0 && snapshots.whole(),
            format!(
                "the unread subscriber lagged and got a whole snapshot after each (one sync, or \
                 its chunks from index 0 in order to the last, nothing between): lagged \
                 {lagged}, {}",
                snapshots.said()
            ),
        );
        let end = lines
            .iter()
            .rfind(|r| text_of(r, "event") == Some("ended"))
            .map(|r| {
                (
                    text_of(r, "how").unwrap_or("?").to_owned(),
                    number_of(r, "partial_bytes"),
                )
            });
        const ENDED: &str = "the subscriber's stream was not closed by kokeWM, nor cut in a line";
        match end {
            None if ends_kept(files) => self.require(
                false,
                format!("{ENDED}: no ended record (the run's helper and client record it)"),
            ),
            None => self.note(format!(
                "{ENDED}: not checked (no ended record: a client before CP-M6-R, as the frozen \
                 acceptance tree's)"
            )),
            Some((how, partial)) => self.require(
                how != "eof" && how != "error" && partial == Some(0),
                format!(
                    "{ENDED}: ended {how}, {} bytes of a line not whole",
                    partial.map_or("?".to_owned(), |p| p.to_string())
                ),
            ),
        }
        self.require(
            invalid == 0 && gaps == 0 && !seqs.is_empty(),
            format!(
                "its lines whole JSON with seq in order: {} lines ({bytes} bytes), {invalid} \
                 not JSON, {gaps} gaps",
                seqs.len()
            ),
        );
        let stream = named(files, "events.jsonl").map(records);
        let said = match stream {
            Some(Ok((_, lines))) => {
                let seqs: Vec<u64> = lines.iter().filter_map(|r| number_of(r, "seq")).collect();
                let gaps = seq_gaps(&lines);
                let lagged = lines.iter().filter(|r| r.get("lagged").is_some()).count();
                Ok(format!(
                    "{} lines, {gaps} gaps, {lagged} lagged",
                    seqs.len()
                ))
                .and_then(|s| {
                    if gaps == 0 && lagged == 0 && !seqs.is_empty() {
                        Ok(s)
                    } else {
                        Err(s)
                    }
                })
            }
            Some(Err(e)) => Err(e),
            None => Err("none".to_owned()),
        };
        let passed = said.is_ok();
        self.require(
            passed,
            format!(
                "kokectl events streamed on without a gap or a lag (events.jsonl): {}",
                said.unwrap_or_else(|e| e)
            ),
        );
        let churned = named(files, "churn.jsonl")
            .and_then(|t| records(t).ok())
            .and_then(|(_, l)| l.last().and_then(|r| number_of(r, "unmapped")));
        self.require(
            churned == Some(CHURN_COUNT),
            format!(
                "the windows churned: {} of {CHURN_COUNT}",
                churned.map_or("none".to_owned(), |c| c.to_string())
            ),
        );
    }

    fn check_debug_ui(&mut self, commands: &[KokectlCommand], files: &RunFiles) {
        let asked = commands
            .iter()
            .any(|c| c.args == "debug ui" && c.exit == Some(0));
        let kept = files
            .s11
            .records
            .iter()
            .any(|(n, t)| n == "ui.txt" && !t.trim().is_empty());
        self.require(
            asked && kept,
            format!("kokectl debug ui's text form kept (ui.txt): asked {asked}, kept {kept}"),
        );
    }

    /// The frames stop while the user keeps still (`sh s11.sh still`: needs_frame stops after
    /// the hover's end): at most [`STILL_FRAMES`] stats lines of a head between the marks.
    fn check_still(
        &mut self,
        files: &RunFiles,
        clock: Result<RunClock, super::clock::ClockUnknown>,
    ) {
        let clock = match clock {
            Ok(clock) => clock,
            Err(e) => return self.require(false, format!("the run's clock: {e}")),
        };
        let (Some(start), Some(end)) = (
            mark_ms(files, clock, "still start"),
            mark_ms(files, clock, "still end"),
        ) else {
            return self.require(
                false,
                "the frames stop when still: no still marks".to_owned(),
            );
        };
        let frames =
            crate::stats_log::parse_tty(files.stats.as_deref().unwrap_or("")).unwrap_or_default();
        let mut per_head: std::collections::BTreeMap<&str, usize> = Default::default();
        for line in &frames {
            let ms = i128::from(line.frame.t_render) / 1_000_000;
            if ms > start + 500 && ms < end {
                *per_head
                    .entry(line.output.as_deref().unwrap_or("?"))
                    .or_default() += 1;
            }
        }
        let most = per_head.values().copied().max().unwrap_or(0);
        self.require(
            most <= STILL_FRAMES,
            format!(
                "the frames stop when still (needs_frame): at most {most} frames a head in the \
                 still 4.5 s"
            ),
        );
    }

    fn check_s11_policy(&mut self, events: &[LogEvent<'_>], files: &RunFiles) {
        let late = events
            .iter()
            .filter(|e| e.says("the policy did not answer a request in time"))
            .count();
        let stead = events
            .iter()
            .any(|e| e.says("FloatingPolicy decides in the policy host's stead"));
        self.require(
            late > 0 && stead,
            format!(
                "FloatingPolicy answered while the host hung: {late} requests not answered in \
                 time, FloatingPolicy decided {stead}"
            ),
        );
        let marks = files.s9.marks.as_deref().unwrap_or("");
        let gave_up = events
            .iter()
            .any(|e| e.says("kokeWM gave up on the policy host: its own declarations apply"));
        self.require(
            marks.contains("giveup end") && gave_up,
            format!("the give-up: the default tree applies ({gave_up})"),
        );
    }

    fn check_s11_edges(
        &mut self,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        commands: &[KokectlCommand],
    ) {
        let rebuilt = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(GPU_RECOVERED))
            .count();
        self.require(
            rebuilt >= EDGES_LOSSES,
            format!("the losses rebuilt: {rebuilt} of {EDGES_LOSSES} at least"),
        );
        let censuses = s9::census_answers(commands);
        let devices = censuses
            .last()
            .and_then(|c| c.census.kinds.iter().find(|(n, ..)| n == "gpu.devices"))
            .map(|&(_, count, _)| count);
        self.require(
            devices == Some(1),
            format!(
                "one GPU device in the last census: {}",
                devices.map_or("no census (sh s11.sh census)".to_owned(), |d| d.to_string())
            ),
        );
        self.check_s11_census_back(events, files, &censuses);
        let ended_bound = WATCHES.iter().all(|w| {
            named(files, w)
                .and_then(|t| records(t).ok())
                .is_some_and(|(_, l)| !l.iter().any(|r| text_of(r, "event") == Some("finished")))
        });
        // CP-M6-R R4-1 (3): each watch but the power control's (told failed at the unplug,
        // before the losses: J-5035) ended after the last loss was rebuilt.
        let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref());
        let last_rebuilt = clock
            .as_ref()
            .ok()
            .and_then(|clock| logged_ms(events, *clock, GPU_RECOVERED).into_iter().max());
        let ends = WatchEnd::of_run(files);
        let early: Vec<String> = ends
            .iter()
            .filter(|(w, _)| *w != WATCHES[3])
            .filter_map(|(w, end)| {
                let (how, t) = end.as_ref()?.how.as_ref()?;
                last_rebuilt
                    .is_some_and(|r| *t < r)
                    .then(|| format!("{w} ended {how} before the last loss was rebuilt"))
            })
            .collect();
        let unchecked = ends.iter().all(|(_, end)| end.is_none()) && !ends_kept(files);
        self.require(
            ended_bound && early.is_empty(),
            format!(
                "the watches stayed bound to the end (no manager finished, each past the last \
                 loss): {ended_bound}{}",
                if unchecked {
                    "; their ends not checked (a recording without them)".to_owned()
                } else if early.is_empty() {
                    String::new()
                } else {
                    format!("; {}", early.join(", "))
                }
            ),
        );
        let watch = OutputWatch::of(&lines_of(files, WATCHES[2]));
        let finished = watch
            .heads
            .iter()
            .any(|(_, h, gone)| h.name.as_deref() == Some(UNPLUGGED) && gone.is_some());
        let new_head = watch.replugged(UNPLUGGED).is_some();
        let (left, back) = group_replugged(&lines_of(files, WATCHES[1]), UNPLUGGED);
        self.require(
            finished && new_head && left && back,
            format!(
                "the watches told DP-4's hotplug: its head finished {finished}, a new head \
                 {new_head}, its workspace group left or removed {left} and came back {back}"
            ),
        );
        let answered = |answer: &str| {
            events
                .iter()
                .filter(|e| {
                    e.logged_in(KOKEWM_CORE)
                        && e.says("an output configuration was answered")
                        && e.field("answer") == Some(answer)
                })
                .count()
        };
        self.note(format!(
            "output configurations answered across the edges (wdisplays, kanshi): cancelled {}, \
             failed {}",
            answered("Cancelled"),
            answered("Failed")
        ));
        let (on_it, stayed) = match RunClock::of(files.clock.as_deref(), files.end_clock.as_deref())
        {
            Ok(clock) => moved_off(
                &lines_of(files, WATCHES[0]),
                mark_ms(files, clock, "unplug start"),
                mark_ms(files, clock, "unplug end"),
            ),
            Err(_) => (0, Vec::new()),
        };
        let moved = on_it - stayed.len();
        self.require(
            on_it > 0 && stayed.is_empty(),
            format!(
                "the windows on {UNPLUGGED} at the unplug went to another output while it was \
                 out (the toplevel watch; a window closed before it moved counts, not moved): \
                 {moved} of {on_it}{}",
                if stayed.is_empty() {
                    String::new()
                } else {
                    format!("; not moved: {}", listed(stayed.iter()))
                }
            ),
        );
        self.check_s11_texts_up_again(events);
        let power = lines_of(files, WATCHES[3]);
        let failed = power.iter().any(|r| text_of(r, "event") == Some("failed"));
        self.note(format!(
            "DP-4's power watch: {} (not bound again after the unplug, m6-s11 2.1: no number of \
             the row reads it)",
            if failed {
                "told failed (the output went at the unplug)"
            } else {
                "bound to the end"
            }
        ));
    }

    /// s11-edges' census (m6-plan 7.1 台帳が基準へ戻る; the audit before S11): the first census
    /// taken before the edges (the first of their marks: `lock start`, `dpms start`, `unplug
    /// start`, `lost N start`) and the last taken after the last loss was rebuilt (CP-M6-R
    /// R4-4: by kokectl.log's times, not by their order alone) compared in the kinds the holds
    /// count in (S9's), none of them above the first in its count or its bytes. A kind below it
    /// is noted: after the rebuilds the new device makes its pipelines, staging and pool images
    /// as it needs them (ADR-021). The pools' idle lists are caches whose size follows the
    /// recent use, not holds, and are not compared.
    fn check_s11_census_back(
        &mut self,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        censuses: &[s9::TimedCensus],
    ) {
        let text = "the census of the holds as before the edges";
        let Some(edges) = marks_utc(files.s9.marks.as_deref().unwrap_or(""))
            .into_iter()
            .filter(|(_, mark)| {
                EDGE_MARKS.iter().any(|m| mark.starts_with(m))
                    || (mark.starts_with("lost ") && mark.ends_with(" start"))
            })
            .map(|(at, _)| at)
            .min()
        else {
            return self.require(
                false,
                format!(
                    "{text}: no mark of the edges in marks.log ({})",
                    EDGE_MARKS.join(", ")
                ),
            );
        };
        let rebuilt = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(GPU_RECOVERED))
            .filter_map(|e| utc_micros(e.time))
            .max()
            .unwrap_or(edges);
        let first = censuses.iter().find(|c| c.at.is_some_and(|at| at < edges));
        let last = censuses
            .iter()
            .rfind(|c| c.at.is_some_and(|at| at > rebuilt));
        let (Some(first), Some(last)) = (first.map(|c| &c.census), last.map(|c| &c.census)) else {
            return self.require(
                false,
                format!(
                    "{text}: {} (sh s11.sh census before the edges and after the last loss; {} \
                     censuses)",
                    if first.is_none() {
                        "no census before the edges"
                    } else {
                        "no census after the last recovery"
                    },
                    censuses.len()
                ),
            );
        };
        let held = |name: &str| {
            !IDLE_CACHES.contains(&name)
                && s9::HOLD_KINDS
                    .iter()
                    .any(|k| name == *k || (k.ends_with('.') && name.starts_with(k)))
        };
        let changes: Vec<_> = super::census::changes(first, last)
            .into_iter()
            .filter(|c| held(&c.name))
            .collect();
        let (above, below): (Vec<_>, Vec<_>) = changes
            .iter()
            .partition(|c| c.after.0 > c.before.0 || c.after.1 > c.before.1);
        self.require_with(
            above.is_empty(),
            if above.is_empty() {
                format!("{text}: none above the start's")
            } else {
                format!("{text}: {} kinds above the start's", above.len())
            },
            above.iter().map(|c| c.named()),
        );
        if !below.is_empty() {
            self.note_with(
                format!("{text}: below the start's after the rebuilds (made again as needed)"),
                below.iter().map(|c| c.named()),
            );
        }
    }

    fn check_s11_cursor(
        &mut self,
        events: &[LogEvent<'_>],
        commands: &[KokectlCommand],
        files: &RunFiles,
    ) {
        let plane = commands
            .iter()
            .filter(|c| c.args == "output status" && c.exit == Some(0))
            .any(|c| c.answer.iter().any(|l| l.contains("cursor: plane")));
        self.require(
            plane,
            format!("an SDR output keeps its cursor on its plane with the decoration: {plane}"),
        );
        let images: Vec<u64> = commands
            .iter()
            .filter(|c| c.args == "debug census" && c.exit == Some(0))
            .filter_map(|c| super::census::parse(&c.answer.join("\n")).ok())
            .filter_map(|c| {
                c.kinds
                    .iter()
                    .find(|(n, ..)| n == "policy.images")
                    .map(|&(_, count, _)| count)
            })
            .collect();
        let marks = files.s9.marks.as_deref().unwrap_or("");
        self.check_s11_replacement_and_metadata(events, files);
        self.require(
            marks.contains("reload")
                && images.len() >= 2
                && images.windows(2).all(|w| w[1] <= w[0]),
            format!(
                "the reload sent no image again (policy.images of the censuses around it): {}",
                images
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(" → ")
            ),
        );
    }

    /// s11-ime: fcitx5's connection bound the toplevel manager, as kokeWM's INFO of each bind
    /// names its client (`comm`); a log of no bind naming its client is a build without the
    /// writer (the watch's own bind is told too).
    fn check_s11_ime_bind(&mut self, events: &[LogEvent<'_>]) {
        let binds: Vec<(&str, &str)> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(TASKBAR_BOUND))
            .filter_map(|e| {
                Some((
                    e.field("comm")?.trim_matches('"'),
                    e.field("version").unwrap_or("?"),
                ))
            })
            .collect();
        let fcitx5: Vec<&str> = binds
            .iter()
            .filter(|(comm, _)| *comm == FCITX5)
            .map(|&(_, version)| version)
            .collect();
        let comms: std::collections::BTreeSet<&str> = binds.iter().map(|&(c, _)| c).collect();
        self.require(
            !fcitx5.is_empty(),
            format!(
                "fcitx5's connection bound the toplevel manager ({TASKBAR_BOUND}'s comm): {}",
                if binds.is_empty() {
                    "no bind names its client (a build without kokeWM's INFO of the bind's \
                     global, version, pid and comm)"
                        .to_owned()
                } else if fcitx5.is_empty() {
                    format!(
                        "not fcitx5; bound by {}",
                        comms.into_iter().collect::<Vec<_>>().join(", ")
                    )
                } else {
                    format!("at version {}", fcitx5.join(", "))
                }
            ),
        );
    }

    /// s11-outputs' numbers of kokeWM's INFO of each head once a heads change is applied: DP-4
    /// back from its hotplug (the output watch's head of that name after its `head_finished`)
    /// in the mode and scale the last change applied before it went (no other, refused or
    /// tested, change applies again), each head's adaptive sync as the watch was told it last
    /// the VRR kokeWM applied last (`vrr applied` and the changes' `vrr`), and each change
    /// keeping the colors wanted of the heads (`wish` = `wish_before`, shown as wanted).
    fn check_s11_heads_after_changes(&mut self, events: &[LogEvent<'_>], files: &RunFiles) {
        let heads: Vec<&LogEvent<'_>> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(HEAD_AFTER_CHANGE))
            .collect();
        let missing = "no line: a build without kokeWM's INFO of each head after a heads change";
        let watch = OutputWatch::of(&lines_of(files, WATCHES[2]));
        let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref());
        let reapplied = match (&clock, watch.replugged(UNPLUGGED)) {
            _ if heads.is_empty() => Err(missing.to_owned()),
            (Err(e), _) => Err(format!("the run's clock: {e}")),
            (_, None) => Err(format!(
                "{UNPLUGGED} was not seen go and come back (the output watch's head_finished and \
                 a new head of its name)"
            )),
            (Ok(clock), Some((gone_ms, back))) => {
                let applied = heads.iter().rfind(|e| {
                    e.field("connector") == Some(UNPLUGGED)
                        && clock
                            .monotonic_ns(e)
                            .is_some_and(|ns| ns / 1_000_000 <= gone_ms)
                });
                match applied {
                    None => Err(format!("no change applied before {UNPLUGGED} went")),
                    Some(applied) => {
                        let mode = applied.field("mode").unwrap_or("-");
                        let scale = applied.field("scale").unwrap_or("-");
                        let same = Some(mode) == back.mode.as_deref()
                            && scale
                                .parse::<f64>()
                                .ok()
                                .zip(back.scale)
                                .is_some_and(|(a, b)| (a - b).abs() < 1e-3);
                        let told = format!(
                            "applied {mode} at {scale}, back {} at {}",
                            back.mode.as_deref().unwrap_or("no mode"),
                            back.scale.map_or("no scale".to_owned(), |s| s.to_string())
                        );
                        if same { Ok(told) } else { Err(told) }
                    }
                }
            }
        };
        let passed = reapplied.is_ok();
        self.require(
            passed,
            format!(
                "after {UNPLUGGED}'s hotplug only the confirmed run-time change applies again: {}",
                reapplied.unwrap_or_else(|e| e)
            ),
        );

        let mut applied_vrr: std::collections::BTreeMap<&str, bool> = Default::default();
        for e in events.iter().filter(|e| e.logged_in(KOKEWM_CORE)) {
            if e.says(VRR_APPLIED)
                && let (Some(output), Some(value)) = (e.field("output"), e.field("value"))
            {
                applied_vrr.insert(output, value == "on");
            } else if e.says(HEAD_AFTER_CHANGE)
                && let (Some(output), Some(value)) = (e.field("connector"), e.field("vrr"))
            {
                applied_vrr.insert(output, value == "on");
            }
        }
        let told = watch.adaptive_sync_now();
        let differ: Vec<String> = told
            .iter()
            .filter(|(name, on)| applied_vrr.get(name.as_str()).copied().unwrap_or(false) != *on)
            .map(|(name, on)| format!("{name} told {on}"))
            .collect();
        self.require(
            !heads.is_empty() && !told.is_empty() && differ.is_empty(),
            format!(
                "adaptive_sync = applied_vrr (the watch's last of each head, kokeWM's VRR applied \
                 last): {}",
                if heads.is_empty() {
                    missing.to_owned()
                } else if told.is_empty() {
                    "no head in the output watch".to_owned()
                } else if differ.is_empty() {
                    format!("{} heads the same", told.len())
                } else {
                    format!("not as applied: {}", differ.join(", "))
                }
            ),
        );

        let changed: Vec<String> = heads
            .iter()
            .filter(|e| {
                let color = e.field("color");
                let wish = e.field("wish");
                wish != e.field("wish_before") || color != wish
            })
            .map(|e| {
                format!(
                    "{} wanted {} before, {} after, shown {}",
                    e.field("connector").unwrap_or("?"),
                    e.field("wish_before").unwrap_or("?"),
                    e.field("wish").unwrap_or("?"),
                    e.field("color").unwrap_or("?")
                )
            })
            .collect();
        self.require(
            !heads.is_empty() && changed.is_empty(),
            format!(
                "the colors wanted kept across each applied change, shown as wanted: {}",
                if heads.is_empty() {
                    missing.to_owned()
                } else if changed.is_empty() {
                    format!("{} heads' lines", heads.len())
                } else {
                    changed.join("; ")
                }
            ),
        );
    }

    /// s11-edges: after each rebuild (`gpu recovered`) the decorations' text rasters went up
    /// again before the next one (kokeWM's INFO once all of them are up, with their count).
    fn check_s11_texts_up_again(&mut self, events: &[LogEvent<'_>]) {
        let mut renewed: Vec<Option<u64>> = Vec::new();
        for e in events.iter().filter(|e| e.logged_in(KOKEWM_CORE)) {
            if e.says(GPU_RECOVERED) {
                renewed.push(None);
            } else if e.says(TEXTS_UP_AGAIN)
                && let Some(last) = renewed.last_mut()
                && last.is_none()
            {
                *last = e.field("rasters").and_then(|r| r.parse().ok());
            }
        }
        let up = renewed.iter().filter(|r| r.is_some_and(|n| n > 0)).count();
        let told = events
            .iter()
            .any(|e| e.logged_in(KOKEWM_CORE) && e.says(TEXTS_UP_AGAIN));
        self.require(
            !renewed.is_empty() && up == renewed.len(),
            format!(
                "the UI's text textures uploaded again after each loss ({TEXTS_UP_AGAIN}): {up} of \
                 {}{}",
                renewed.len(),
                if told {
                    format!(
                        ", rasters {}",
                        renewed
                            .iter()
                            .map(|r| r.map_or("none".to_owned(), |n| n.to_string()))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                } else {
                    " (no line: a build without kokeWM's INFO of the rasters up again)".to_owned()
                }
            ),
        );
    }

    /// s11-cursor's numbers of kokeWM's INFO of each output's cursor path and the test
    /// client's metadata-mode captures (`cursor-OUTPUT.jsonl`): a replacing cursor was
    /// composited, on no more outputs at once than its picture touches; and each capture's
    /// frames are the plain cursor's alone (one size on an output: a replacement's picture
    /// is another), one of them during or about a replacement's stretch on its output.
    fn check_s11_replacement_and_metadata(&mut self, events: &[LogEvent<'_>], files: &RunFiles) {
        let clock = RunClock::of(files.clock.as_deref(), files.end_clock.as_deref());
        let mut paths: std::collections::BTreeMap<&str, &str> = Default::default();
        let mut most = 0;
        let mut stretches: Vec<(String, i128, Option<i128>)> = Vec::new();
        let told: Vec<&LogEvent<'_>> = events
            .iter()
            .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(CURSOR_PATH))
            .collect();
        for e in &told {
            let (Some(output), Some(path)) = (e.field("output"), e.field("cursor")) else {
                continue;
            };
            let ms = clock
                .as_ref()
                .ok()
                .and_then(|c| c.monotonic_ns(e))
                .map_or(0, |ns| ns / 1_000_000);
            let was = paths.insert(output, path);
            if was == Some(REPLACED)
                && path != REPLACED
                && let Some(open) = stretches
                    .iter_mut()
                    .rev()
                    .find(|(o, _, end)| o == output && end.is_none())
            {
                open.2 = Some(ms);
            }
            if path == REPLACED && was != Some(REPLACED) {
                stretches.push((output.to_owned(), ms, None));
            }
            most = most.max(paths.values().filter(|p| **p == REPLACED).count());
        }
        self.require(
            !stretches.is_empty() && most <= REPLACED_AT_ONCE,
            format!(
                "only the outputs under a replacing cursor composite it ({CURSOR_PATH}): {}",
                if told.is_empty() {
                    "no line: a build without kokeWM's INFO of each output's cursor path".to_owned()
                } else if stretches.is_empty() {
                    "no output composited a replacement".to_owned()
                } else {
                    format!(
                        "{} stretches, at most {most} outputs at once (of {REPLACED_AT_ONCE})",
                        stretches.len()
                    )
                }
            ),
        );

        let captures: Vec<(&str, Vec<Value>)> = files
            .s11
            .records
            .iter()
            .filter_map(|(name, text)| {
                let output = name.strip_prefix("cursor-")?.strip_suffix(".jsonl")?;
                Some((output, records(text).map(|(_, l)| l).unwrap_or_default()))
            })
            .collect();
        let mut problems = Vec::new();
        let mut during = 0;
        for (output, lines) in &captures {
            let frames: Vec<&Value> = lines
                .iter()
                .filter(|r| text_of(r, "event") == Some("cursor"))
                .collect();
            let sizes: std::collections::BTreeSet<String> = frames
                .iter()
                .filter_map(|r| r.get("size").map(Value::to_string))
                .collect();
            if sizes.len() != 1 {
                problems.push(format!("{output}: {} sizes of frames", sizes.len()));
            }
            let near = frames.iter().any(|r| {
                let t = t_of(r);
                stretches.iter().any(|(o, start, end)| {
                    o == output
                        && t >= start - METADATA_SLACK_MS
                        && end.is_none_or(|end| t <= end + METADATA_SLACK_MS)
                })
            });
            during += usize::from(near);
        }
        self.require(
            !captures.is_empty() && problems.is_empty() && during > 0,
            format!(
                "the metadata mode tells the plain cursor alone (the test client's cursor-*.jsonl): \
                 {}",
                if captures.is_empty() {
                    "no capture of the cursor as metadata (sh s11.sh cursors)".to_owned()
                } else if !problems.is_empty() {
                    problems.join("; ")
                } else if during == 0 {
                    "no frame during a replacement on its output".to_owned()
                } else {
                    format!(
                        "{} outputs of one size each, {during} with a frame during a replacement",
                        captures.len()
                    )
                }
            ),
        );
    }

    /// The test client's calls of the portal (`portal-NAME.jsonl`), every one the runbook
    /// makes: each called once and answered once, but the one Ctrl+C stopped, whose caller left
    /// before an answer (the portal closes its request); the pictures answered with one, the
    /// pick a color of its own, the lock's call cancelled with kokeWM's pick ended by the lock
    /// (xdp-gnome answers kokeWM's cancel with 2, as a failure: kokeWM's log tells them apart).
    fn check_s11_portal(&mut self, events: &[LogEvent<'_>], files: &RunFiles) {
        let told = |name: &str, event: &str| -> Option<Vec<Value>> {
            named(files, &format!("portal-{name}.jsonl"))?;
            Some(
                lines_of(files, &format!("portal-{name}.jsonl"))
                    .into_iter()
                    .filter(|r| text_of(r, "event") == Some(event))
                    .collect(),
            )
        };
        let mut wrong: Vec<String> = Vec::new();
        for name in PORTAL_CALLS {
            let (Some(called), Some(answered)) = (told(name, "called"), told(name, "response"))
            else {
                wrong.push(format!("{name} not recorded"));
                continue;
            };
            let expected = usize::from(name != CANCELLED_CALL);
            if called.len() != 1 || answered.len() != expected {
                wrong.push(format!(
                    "{name} called {}, answered {}",
                    called.len(),
                    answered.len()
                ));
            }
        }
        self.require(
            wrong.is_empty(),
            format!(
                "each portal call of the runbook ({}) answered once, {CANCELLED_CALL} (Ctrl+C) not \
                 at all: {}",
                PORTAL_CALLS.join(", "),
                if wrong.is_empty() {
                    "so".to_owned()
                } else {
                    wrong.join("; ")
                }
            ),
        );
        let answer = |name: &str| told(name, "response").and_then(|r| r.into_iter().next());
        let pictures: Vec<String> = PICTURE_CALLS
            .iter()
            .map(|&name| match answer(name) {
                Some(r) => format!(
                    "{name} {}{}",
                    number_of(&r, "response").map_or("?".to_owned(), |c| c.to_string()),
                    if r.get("uri").and_then(Value::as_bool) == Some(true) {
                        " uri"
                    } else {
                        ""
                    }
                ),
                None => format!("{name} none"),
            })
            .collect();
        self.require(
            pictures.iter().all(|p| p.ends_with(" 0 uri")),
            format!(
                "the pictures' calls answered a picture (response 0 with its uri): {}",
                pictures.join(", ")
            ),
        );
        let color_of = |name: &str| {
            answer(name)
                .filter(|r| number_of(r, "response") == Some(0))
                .and_then(|r| r.get("color").cloned())
                .filter(|c| c.as_array().is_some_and(|c| c.len() == 3))
        };
        let color = color_of(PICK_CALL);
        self.require(
            color.is_some(),
            format!(
                "PickColor answered a color (portal-{PICK_CALL}.jsonl): {}",
                color.map_or("none".to_owned(), |c| c.to_string())
            ),
        );
        let marks = marks_utc(files.s9.marks.as_deref().unwrap_or(""));
        let marked = |start: &str| {
            marks
                .iter()
                .find(|(_, mark)| mark.starts_with(start))
                .map(|&(micros, _)| micros)
        };
        let switched = |on: &str| {
            files
                .kokectl_log
                .as_deref()
                .map(kokectl_log::commands)
                .unwrap_or_default()
                .iter()
                .any(|c| c.args == format!("output DP-2 hdr {on}") && c.exit == Some(0))
        };
        let in_hdr = match (
            marked("hdr on end exit=0"),
            marked(&format!("portal {HDR_PICK_CALL} start")),
            marked(&format!("portal {HDR_PICK_CALL} end")),
            marked("hdr off start"),
        ) {
            (Some(on), Some(start), Some(end), Some(off)) => on <= start && end <= off,
            _ => false,
        } && switched("on")
            && switched("off");
        let hdr_color = color_of(HDR_PICK_CALL);
        self.require(
            in_hdr && hdr_color.is_some(),
            format!(
                "the pick on DP-2 in HDR made while DP-2 was switched to HDR and answered a color \
                 (kokectl output DP-2 hdr on before it and off after it, unsaved; \
                 portal-{HDR_PICK_CALL}.jsonl): switched {in_hdr}, {}",
                hdr_color.map_or("no color".to_owned(), |c| c.to_string())
            ),
        );
        let locked = answer(LOCKED_CALL).and_then(|r| number_of(&r, "response"));
        let ended_by_lock = events.iter().any(|e| {
            e.logged_in(KOKEWM_CORE)
                && e.says("a pick ends")
                && e.field("ending") == Some("Aborted(Lock)")
        });
        self.require(
            locked.is_some_and(|code| code != 0) && ended_by_lock,
            format!(
                "the call the lock interrupted answered cancelled (portal-{LOCKED_CALL}.jsonl): \
                 response {}, a pick of kokeWM's ended by the lock {ended_by_lock}",
                locked.map_or("none".to_owned(), |c| c.to_string())
            ),
        );
        // A call's line is the one of the pick that started within its marks, found by that
        // pick's id later in the run's log, however late it came (CP-M6-R R1-2; J-5079).
        let within = |name: &str, message: &str, kind: &str| {
            let bounds = marked(&format!("portal {name} start"))
                .zip(marked(&format!("portal {name} end")))
                .ok_or_else(|| format!("{name} not marked"))?;
            pick_lines(events, bounds, name, message, kind)
        };
        let written = events
            .iter()
            .any(|e| e.logged_in(KOKEWM_CORE) && e.says(PICTURE_ANSWERED));
        let sizes: Vec<(bool, String)> = PICTURE_CALLS
            .iter()
            .map(
                |&name| match within(name, PICTURE_ANSWERED, SHOT_KIND).as_deref() {
                    Ok([one]) => picture_size(name, one),
                    Ok(more) => (false, format!("{name} {} pictures", more.len())),
                    Err(why) => (false, why.to_owned()),
                },
            )
            .collect();
        self.require(
            written && sizes.iter().all(|(ok, _)| *ok),
            format!(
                "the pictures' sizes as 3 の 56 makes them (the largest scale of the outputs under \
                 the area, each side the logical one at it with a half rounded down; the area's \
                 across two outputs; kokeWM's `{PICTURE_ANSWERED}` within each call): {}",
                if written {
                    sizes
                        .into_iter()
                        .map(|(_, text)| text)
                        .collect::<Vec<_>>()
                        .join("; ")
                } else {
                    format!("no `{PICTURE_ANSWERED}` in kokewm's log (a build without its writer)")
                }
            ),
        );
        let told = events.iter().any(|e| {
            e.logged_in(KOKEWM_CORE) && e.says(COLOR_PICKED) && e.field("output").is_some()
        });
        let answered_color = |name: &str| {
            color_of(name)
                .and_then(|c| {
                    c.as_array()
                        .map(|c| c.iter().filter_map(Value::as_f64).collect())
                })
                .and_then(|c: Vec<f64>| <[f64; 3]>::try_from(c).ok())
        };
        let picked = |name: &str, hdr: bool| -> (bool, String, Option<[f64; 3]>) {
            let lines = match within(name, COLOR_PICKED, COLOR_KIND) {
                Ok(lines) => lines,
                Err(why) => return (false, why, None),
            };
            let [one] = &lines[..] else {
                return (false, format!("{name} {} colors", lines.len()), None);
            };
            let output = one.field("output").unwrap_or("?");
            let shown = one.field("hdr").and_then(|h| h.parse::<bool>().ok());
            let color = one.field("color").and_then(parse_color);
            let answer = answered_color(name);
            let mut text = format!(
                "{name} {output} hdr {} {}",
                shown.map_or("?".to_owned(), |h| h.to_string()),
                one.field("color").unwrap_or("?")
            );
            let on = output == PICKED_OUTPUT;
            if !on {
                text += &format!(" (not on {PICKED_OUTPUT})");
            }
            if shown != Some(hdr) {
                text += &format!(" (hdr {hdr} expected)");
            }
            let same = matches!((color, answer), (Some(a), Some(b)) if codes_apart(a, b) < 1e-6);
            if !same {
                text += " (not its call's answer)";
            }
            (on && shown == Some(hdr) && same, text, color)
        };
        let (sdr_ok, sdr_text, sdr) = picked(PICK_CALL, false);
        let (hdr_ok, hdr_text, hdr) = picked(HDR_PICK_CALL, true);
        let apart = sdr.zip(hdr).map(|(a, b)| codes_apart(a, b));
        self.require(
            told && sdr_ok && hdr_ok && apart.is_some_and(|codes| codes <= SDR_CODES + 1e-6),
            format!(
                "the PickColor on DP-2 in HDR answered the SDR value (kokeWM's `{COLOR_PICKED}` \
                 within portal {PICK_CALL} and portal {HDR_PICK_CALL}: {PICKED_OUTPUT}, not in HDR \
                 then in HDR, each the color its call answered, the HDR one within {SDR_CODES} \
                 code of the SDR one on the same pixel): {}",
                if told {
                    format!(
                        "{sdr_text}; {hdr_text}; {}",
                        apart.map_or("no two colors to compare".to_owned(), |codes| format!(
                            "{} codes off",
                            codes.round()
                        ))
                    )
                } else {
                    format!(
                        "no `{COLOR_PICKED}` with its output in kokewm's log (a build without \
                         its writer)"
                    )
                }
            ),
        );
    }

    fn check_s11_indicator(&mut self, files: &RunFiles) {
        let stream = lines_of(files, "events.jsonl");
        let captures: Vec<bool> = stream
            .iter()
            .filter(|r| text_of(r, "event") == Some("capture"))
            .filter_map(|r| r.get("active").and_then(Value::as_bool))
            .collect();
        let started_and_ended = captures.contains(&true) && captures.last() == Some(&false);
        self.require(
            started_and_ended,
            format!("the capture's start and end in kokectl events: {captures:?}"),
        );
        let counted = files
            .s11
            .records
            .iter()
            .find(|(n, _)| n == "indicator-frames.txt")
            .map(|(_, t)| t.trim().to_owned());
        let none = counted.as_deref().is_some_and(|t| {
            t.split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .any(|w| w[0] == "indicator_pixels" && w[1] == "0")
                && !t.starts_with("frames 0 ")
        });
        self.require(
            none,
            format!(
                "no indicator pixel in the recording: {}",
                counted.unwrap_or_else(|| "not counted (sh s11.sh frames RECORDING)".to_owned())
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{S11Row, session_summary};
    use crate::tty_report::Report;
    use crate::tty_report::kokewm_log;
    use crate::tty_report::run_dir::{RunFiles, S9Files, S11Files};

    const BUILD: &str = "61ddb5c160b9-e3b0c44298fc-e3b0c44298fc";
    /// The run's clock: 2026-10-22T01:00:00Z is CLOCK_MONOTONIC's 1 s (1000 ms).
    const START: &str = "clock: realtime_ns=1792630800000000000 monotonic_ns=1000000000";
    const END: &str = "clock: realtime_ns=1792630900000000000 monotonic_ns=101000000000";

    fn artifacts() -> String {
        let sha = "a".repeat(64);
        format!(
            "build: {BUILD}\ncommit: {}\nkokewm sha256: {sha}\nconfig sha256: {sha}\nhost build: \
             {BUILD}\nKokeSdkApi: 3\nkokectl sha256: {sha}\nsmithay: {} patch sha256 {sha}\n\
             policy sha256: {sha}\npackages sha256: {sha}\nwaybar config sha256: {sha}\n\
             waybar style sha256: {sha}\n",
            "c".repeat(40),
            "d".repeat(40)
        )
    }

    /// A kokewm log line at `s` seconds after 01:00:00.
    fn at(s: u32, line: &str) -> String {
        format!(
            "2026-10-22T01:{:02}:{:02}.000000Z  {line}\n",
            s / 60,
            s % 60
        )
    }

    /// The watches' records of this build, empty but for `extra`.
    fn watches(extra: &[(&str, &str)]) -> Vec<(String, String)> {
        let build = format!("{{\"build\":\"{BUILD}\"}}\n");
        super::WATCHES
            .iter()
            .map(|w| {
                let more = extra
                    .iter()
                    .filter(|(name, _)| name == w)
                    .map(|(_, text)| *text)
                    .collect::<String>();
                ((*w).to_owned(), format!("{build}{more}"))
            })
            .chain(
                extra
                    .iter()
                    .filter(|(name, _)| !super::WATCHES.contains(name))
                    .map(|(n, t)| ((*n).to_owned(), (*t).to_owned())),
            )
            .collect()
    }

    fn run(run: &str, log: &str, records: Vec<(String, String)>, marks: &str) -> RunFiles {
        RunFiles {
            name: format!("20261022-010000-{run}"),
            run: run.to_owned(),
            build: Some(BUILD.to_owned()),
            clock: Some(START.to_owned()),
            end_clock: Some(END.to_owned()),
            kokewm_log: Some(log.to_owned()),
            run_artifacts: Some(artifacts()),
            s9: S9Files {
                marks: Some(marks.to_owned()),
                ..S9Files::default()
            },
            s11: S11Files {
                records,
                ..S11Files::default()
            },
            ..RunFiles::default()
        }
    }

    fn empty_report(name: &str) -> Report {
        Report {
            name: name.to_owned(),
            checks: Vec::new(),
        }
    }

    /// The lines of `report` that start (after their verdict) with `start`: whether each
    /// passed, and its text.
    fn line(report: &Report, start: &str) -> (bool, String) {
        let all = report.to_string();
        let found = all
            .lines()
            .find(|l| l.len() > 8 && l[8..].starts_with(start))
            .unwrap_or_else(|| panic!("no {start} in {all}"));
        (found[..6].trim() == "ok", found[8..].to_owned())
    }

    fn row(files: &RunFiles, row: S11Row) -> Report {
        let log = files.kokewm_log.clone().unwrap_or_default();
        let events = kokewm_log::events(&log);
        let mut report = empty_report(&files.name);
        report.check_s11_row(row, &events, files);
        report
    }

    /// The first line binds the run to its build, the staged host, the held packages, the
    /// waybar copy and the stage Welcome chose (m6-plan 7.0; m6-s11 1.4).
    #[test]
    fn the_first_line_binds_the_build_the_waybar_copy_and_the_stage() {
        let log = at(
            1,
            "INFO kokewm_core::app::policy: a policy host was welcomed version=3 connections=1 resets=0",
        );
        let files = run("s11-taskbar", &log, watches(&[]), "");
        let events = kokewm_log::events(&log);
        let mut report = empty_report("first");
        report.check_s11_artifacts(&files, &events);
        let (passed, text) = line(&report, "artifacts (m6-plan 7.0): build ");
        assert!(passed, "{text}");
        assert!(
            text.contains(" waybar config=") && text.ends_with("welcomed in stage 3"),
            "{text}"
        );
        let mut files = files;
        files.run_artifacts = Some(artifacts().replace("waybar style sha256: ", "waybar: "));
        let mut report = empty_report("first");
        report.check_s11_artifacts(&files, &events);
        let (passed, text) = line(&report, "artifacts (m6-plan 7.0): ");
        assert!(!passed && text.contains("waybar style sha256"), "{text}");
    }

    /// s11-check names the stages kokeWM speaks as the contract crate has them (it speaks up to
    /// stage 4 since M7's E1, and the host meets it at 4 since E4: J-5649, J-6272; up to stage
    /// 5 since M8's step K, the host meeting it there with step K2); a host welcomed at a lower
    /// stage than the highest no longer passes.
    #[test]
    fn the_check_row_names_the_stages_kokewm_speaks() {
        let versions = koke_policy::session::PROTOCOL_VERSIONS;
        let highest = versions.highest();
        let stage = format!("Welcome chose stage {highest} ");
        let welcomed = |version| {
            at(
                1,
                &format!(
                    "INFO kokewm_core::app::policy: a policy host was welcomed version={version} connections=1 resets=0"
                ),
            )
        };
        for lower in 3..highest {
            let log = welcomed(lower);
            let files = run("s11-check", &log, watches(&[]), "");
            let report = row(&files, S11Row::Check);
            let (passed, text) = line(&report, &stage);
            assert!(!passed, "{text}");
        }
        let log = welcomed(highest);
        let files = run("s11-check", &log, watches(&[]), "");
        let report = row(&files, S11Row::Check);
        let (passed, text) = line(&report, &stage);
        assert!(passed, "{text}");
        let range = format!("(kokeWM [{}, {}])", versions.lowest(), versions.highest());
        assert!(text.contains(&range), "{text}");
    }

    /// Every watch recorded by this build's client; no record or log line holds the test
    /// windows' mark (2.1 の 14).
    #[test]
    fn the_records_are_this_builds_and_hold_no_title() {
        let files = run("s11-taskbar", "", bound_watches(None), "");
        let mut report = empty_report("records");
        report.check_s11_records(&files);
        assert!(report.passed(), "{report}");

        let mut records = bound_watches(None);
        records.retain(|(n, _)| n != "watch-power.jsonl" && n != "watch-toplevels.jsonl");
        records.push((
            "watch-toplevels.jsonl".to_owned(),
            "{\"build\":\"another\"}\n".to_owned(),
        ));
        records.push((
            "events.jsonl".to_owned(),
            "{\"seq\":1,\"event\":\"x\",\"title\":\"S11-TITLE-1\"}\n".to_owned(),
        ));
        let files = run("s11-taskbar", "", records, "");
        let mut report = empty_report("records");
        report.check_s11_records(&files);
        let all = report.to_string();
        assert!(!report.passed(), "{all}");
        assert!(
            line(&report, "the test client's watch-power.jsonl: ")
                .1
                .ends_with("none")
        );
        assert!(
            line(&report, "the test client's watch-toplevels.jsonl: ")
                .1
                .contains("another"),
            "{all}"
        );
        assert!(
            line(&report, "no record, stream or log line holds")
                .1
                .ends_with("events.jsonl"),
            "{all}"
        );
    }

    /// kokeWM's `started client` line of a test window holds the mark only as tty-run.sh's
    /// command line (s11_window's `--title`) gave it, which every S11 run with a test window
    /// logs: it passes; the mark anywhere else in the log still fails.
    #[test]
    fn the_mark_in_a_started_clients_command_is_the_scripts() {
        let started = at(
            1,
            "INFO kokewm_core::app::launch: started client pid=4100 cmd=\"foot \
             --config=/dev/null -o csd.preferred=none --title S11-TITLE-1 sh -c echo\\\\ \
             S11-TITLE-1\\\\;\\\\ exec\\\\ sleep\\\\ 36000\"",
        );
        let files = run("s11-taskbar", &started, bound_watches(None), "");
        let mut report = empty_report("records");
        report.check_s11_records(&files);
        assert!(report.passed(), "{report}");

        let leaked = started
            + &at(
                2,
                "DEBUG kokewm_core::app::shell: a toplevel's title title=\"S11-TITLE-1\"",
            );
        let files = run("s11-taskbar", &leaked, watches(&[]), "");
        let mut report = empty_report("records");
        report.check_s11_records(&files);
        let (passed, text) = line(&report, "no record, stream or log line holds");
        assert!(!passed && text.ends_with("kokewm.log"), "{text}");
    }

    /// s11-workspaces: the commit while locked, then after the unlock the workspace active
    /// with one done; a done while locked fails it; the bundle's one done; an activation after
    /// the give-up.
    #[test]
    fn s11_workspaces_needs_the_commit_held_until_the_unlock() {
        let log = at(10, "INFO kokewm_core::app::lock: session locked")
            + &at(25, "INFO kokewm_core::app::lock: session unlocked");
        let activate = "{\"t\":10000,\"event\":\"bound\",\"output\":\"DP-4\",\"group\":1,\"workspace\":5}\n\
             {\"t\":20000,\"event\":\"committed\",\"workspaces\":[5]}\n\
             {\"t\":26050,\"event\":\"state\",\"workspace\":5,\"state\":1}\n\
             {\"t\":26050,\"event\":\"done\"}\n";
        let bundle = "{\"t\":40000,\"event\":\"committed\",\"workspaces\":[5,2]}\n\
             {\"t\":40100,\"event\":\"state\",\"workspace\":2,\"state\":1}\n\
             {\"t\":40100,\"event\":\"done\"}\n";
        let watch = "{\"t\":71000,\"event\":\"state\",\"workspace\":3,\"state\":1}\n\
             {\"t\":86000,\"event\":\"state\",\"workspace\":4,\"state\":1}\n";
        let marks = "2026-10-22T01:01:05.000000Z giveup end\n";
        let restart = "2026-10-22T01:01:20.000000Z exit=0 kokectl policy restart\n";
        let log = log
            + &at(
                82,
                "INFO kokewm_core::app::policy: a policy host was welcomed version=3",
            );
        let records = watches(&[
            ("activate.jsonl", activate),
            ("bundle.jsonl", bundle),
            ("watch-workspaces.jsonl", watch),
        ]);
        let workspaces = |records: Vec<(String, String)>, restart: &str| {
            let mut files = run("s11-workspaces", &log, records, marks);
            files.kokectl_log = Some(restart.to_owned());
            row(&files, S11Row::Workspaces)
        };
        let report = workspaces(records.clone(), restart);
        assert!(report.passed(), "{report}");
        // No activation after the host came back, or no restart: the click with the host
        // restarted is not judged, which fails.
        let mut before_restart = records.clone();
        before_restart.retain(|(n, _)| n != "watch-workspaces.jsonl");
        before_restart.push((
            "watch-workspaces.jsonl".to_owned(),
            format!(
                "{{\"build\":\"{BUILD}\"}}\n{{\"t\":71000,\"event\":\"state\",\"workspace\":3,\"state\":1}}\n"
            ),
        ));
        for (records, restart) in [(before_restart, restart), (records.clone(), "")] {
            let report = workspaces(records, restart);
            let (passed, text) = line(
                &report,
                "a workspace activated after kokectl policy restart",
            );
            assert!(!passed, "{text}");
        }

        let early = activate.replace(
            "{\"t\":26050,\"event\":\"state\"",
            "{\"t\":21000,\"event\":\"done\"}\n{\"t\":26050,\"event\":\"state\"",
        );
        let mut records = records;
        records.retain(|(n, _)| n != "activate.jsonl");
        records.push(("activate.jsonl".to_owned(), early));
        let report = workspaces(records, restart);
        let (passed, text) = line(&report, "after the unlock, the workspace active");
        assert!(!passed && text.contains("dones while locked 1"), "{text}");
    }

    /// CP-M6-R R4-6: s11-taskbar judges each handle as its `done` leaves it: a minimized
    /// window told on no output at a `done` fails, whichever of its leave and its state came
    /// first; an output entered twice is one output (not across two).
    #[test]
    fn s11_taskbar_judges_each_handle_at_its_done() {
        let ev = |t: u32, event: &str, rest: &str| {
            format!("{{\"t\":{t},\"event\":\"{event}\",\"handle\":1{rest}}}\n")
        };
        let states = ev(
            1,
            "state",
            ",\"state\":[\"maximized\",\"fullscreen\",\"activated\"]",
        ) + &ev(1, "done", "")
            + &ev(2, "output_enter", ",\"output\":\"DP-2\"")
            + &ev(2, "done", "")
            + &ev(3, "output_leave", ",\"output\":\"DP-2\"")
            + &ev(3, "done", "");
        let judged = |toplevels: &str| {
            let records = watches(&[(
                "watch-toplevels.jsonl",
                &format!("{toplevels}{}", ev(90, "closed", "")),
            )]);
            row(&run("s11-taskbar", "", records, ""), S11Row::Taskbar)
        };
        const KEPT: &str = "a minimized window stays on its output";
        const ACROSS: &str = "a window's outputs followed the drag";
        let enter4 = ev(10, "output_enter", ",\"output\":\"DP-4\"");
        let leave4 = ev(10, "output_leave", ",\"output\":\"DP-4\"");
        let minimized = ev(10, "state", ",\"state\":[\"minimized\"]");
        let done = ev(10, "done", "");
        let across = ev(20, "output_enter", ",\"output\":\"DP-2\"")
            + &ev(20, "output_enter", ",\"output\":\"DP-4\"")
            + &ev(20, "done", "");
        let kept = format!("{states}{enter4}{minimized}{done}{across}");
        let report = judged(&kept);
        assert!(report.passed(), "{report}");
        for order in [
            format!("{states}{enter4}{minimized}{leave4}{done}{across}"),
            format!("{states}{enter4}{leave4}{minimized}{done}{across}"),
        ] {
            let (passed, text) = line(&judged(&order), KEPT);
            assert!(!passed && text.contains("1 told on none"), "{text}");
        }
        let twice = format!("{states}{enter4}{enter4}{done}{minimized}{done}");
        let (passed, text) = line(&judged(&twice), ACROSS);
        assert!(!passed && text.ends_with("0 times"), "{text}");
    }

    /// CP-M6-R R4-3: the bundle's `done` is the one after its `committed` line (the client's
    /// `t` is whole ms: with `--after 0` the commit, its state and its done come in the same
    /// ms); a done before the commit does not count, and the record needs exactly one commit.
    #[test]
    fn s11_workspaces_orders_the_bundle_by_its_lines() {
        let log = at(10, "INFO kokewm_core::app::lock: session locked")
            + &at(25, "INFO kokewm_core::app::lock: session unlocked");
        let activate = "{\"t\":20000,\"event\":\"committed\",\"workspaces\":[5]}\n\
             {\"t\":26050,\"event\":\"state\",\"workspace\":5,\"state\":1}\n\
             {\"t\":26050,\"event\":\"done\"}\n";
        let marks = "2026-10-22T01:01:05.000000Z giveup end\n";
        let judged = |bundle: &str| {
            let records = watches(&[("activate.jsonl", activate), ("bundle.jsonl", bundle)]);
            row(
                &run("s11-workspaces", &log, records, marks),
                S11Row::Workspaces,
            )
        };
        const BUNDLE: &str = "the two outputs' bundled commit told one done";
        let same_ms = "{\"t\":40000,\"event\":\"committed\",\"workspaces\":[5,2]}\n\
             {\"t\":40000,\"event\":\"state\",\"workspace\":2,\"state\":1}\n\
             {\"t\":40000,\"event\":\"done\"}\n";
        let (passed, text) = line(&judged(same_ms), BUNDLE);
        assert!(passed, "{text}");
        let done_before = "{\"t\":40000,\"event\":\"done\"}\n\
             {\"t\":40000,\"event\":\"committed\",\"workspaces\":[5,2]}\n";
        let (passed, text) = line(&judged(done_before), BUNDLE);
        assert!(!passed && text.contains(": 0"), "{text}");
        let twice = format!("{same_ms}{same_ms}");
        let (passed, text) = line(&judged(&twice), BUNDLE);
        assert!(!passed && text.contains("2 commits"), "{text}");

        // The activation's done in the ms of the unlock, and its commit's lines in order.
        let same = activate.replace("26050", "26000");
        let records = watches(&[("activate.jsonl", &same), ("bundle.jsonl", same_ms)]);
        let report = row(
            &run("s11-workspaces", &log, records, marks),
            S11Row::Workspaces,
        );
        let (passed, text) = line(&report, "after the unlock, the workspace active");
        assert!(passed, "{text}");
    }

    /// s11-outputs: a test answered, the refused configuration failed, outputs.toml the same,
    /// the turns' p99 at most 250 ms; a slower p99 fails; the numbers whose writers' lines
    /// are missing fail as such.
    #[test]
    fn s11_outputs_holds_the_turns_p99_and_the_refusal() {
        let answered = |kind: &str, answer: &str| {
            format!(
                "INFO kokewm_core::app::shell::heads::served: an output configuration was \
                 answered kind={kind} answer={answer}"
            )
        };
        let log = |held: u64| {
            at(10, &answered("Test", "Succeeded"))
                + &at(
                    11,
                    &format!(
                        "INFO kokewm_core::app::tty::heads_change: the heads changed held_us={held}"
                    ),
                )
                + &at(
                    12,
                    "WARN kokewm_core::app::tty::heads_change: the heads change was refused; nothing changed refusal=x held_us=1000",
                )
                + &at(12, &answered("Apply", "Failed"))
        };
        let sha = "outputs.toml sha256: abc\nDP-2 ...\n";
        let records = watches(&[("outputs-before.txt", sha), ("outputs-after.txt", sha)]);
        let report = row(
            &run("s11-outputs", &log(90_000), records.clone(), ""),
            S11Row::Outputs,
        );
        let all = report.to_string();
        for start in [
            "outputs.toml unchanged",
            "wlr-randr --dryrun answered",
            "the refused configuration",
            "the loop held by a configuration change",
        ] {
            assert!(line(&report, start).0, "{start}: {all}");
        }
        for start in [
            "after DP-4's hotplug only the confirmed",
            "adaptive_sync = applied_vrr",
            "the colors wanted kept",
        ] {
            let (passed, text) = line(&report, start);
            assert!(
                !passed && text.contains("no line: a build without"),
                "{text}"
            );
        }
        let report = row(
            &run("s11-outputs", &log(300_000), records, ""),
            S11Row::Outputs,
        );
        let (passed, text) = line(&report, "the loop held by a configuration change");
        assert!(!passed && text.ends_with("300.0 ms"), "{text}");
    }

    /// A kokewm log line at `s` seconds and `us` microseconds after 01:00:00.
    fn at_us(s: u32, us: u32, line: &str) -> String {
        format!(
            "2026-10-22T01:{:02}:{:02}.{us:06}Z  {line}\n",
            s / 60,
            s % 60
        )
    }

    /// CP-M6-R R4-2: the p99 is of whole configuration changes (each heads change's outcome
    /// line, the rolled back ones among them, and a turn outside any heads change: a hotplug's,
    /// kokectl's), not of the changes and their own turns mixed; the turns' p99 is noted
    /// apart. Two slow changes in a hundred fail it, though their turns were fast.
    #[test]
    fn s11_outputs_takes_the_p99_of_whole_changes() {
        const TURN: &str =
            "INFO kokewm_core::app::tty::arbitration: the configuration turn held the loop";
        const CHANGED: &str = "INFO kokewm_core::app::tty::heads_change: the heads changed";
        let changes = |slow: &str| {
            let mut log = String::new();
            for i in 0..100u32 {
                let s = 10 + i;
                if i < 98 {
                    log += &at_us(s, 5000, &format!("{TURN} held_us=10000 refused=false"));
                    log += &at_us(s, 20000, &format!("{CHANGED} held_us=20000"));
                } else {
                    log += &at_us(s, 100_000, &format!("{TURN} held_us=10000 refused=false"));
                    log += &at_us(s, 300_000, &slow.replace("{held}", "300000"));
                }
            }
            log
        };
        let sha = "outputs.toml sha256: abc\nDP-2 ...\n";
        let records = watches(&[("outputs-before.txt", sha), ("outputs-after.txt", sha)]);
        const P99: &str = "the loop held by a configuration change";
        for slow in [
            format!("{CHANGED} held_us={{held}}"),
            "ERROR kokewm_core::app::tty::heads_change: the heads change was rolled back \
             connector=DP-4 cause=x held_us={held}"
                .to_owned(),
            "ERROR kokewm_core::app::tty::heads_change: the heads change could not be rolled \
             back connector=DP-4 cause=x off=[] held_us={held}"
                .to_owned(),
        ] {
            let report = row(
                &run("s11-outputs", &changes(&slow), records.clone(), ""),
                S11Row::Outputs,
            );
            let (passed, text) = line(&report, P99);
            assert!(
                !passed && text.contains("100 changes") && text.ends_with("300.0 ms"),
                "{slow}: {text}"
            );
            let (_, text) = line(&report, "the configuration turns alone");
            assert!(
                text.contains("100 turns") && text.ends_with("10.0 ms"),
                "{text}"
            );
        }
        // The two slow changes at the line pass; a turn outside a heads change (a hotplug's)
        // is a whole change of its own.
        let fast = changes(&format!("{CHANGED} held_us=250000"));
        let report = row(
            &run("s11-outputs", &fast, records.clone(), ""),
            S11Row::Outputs,
        );
        let (passed, text) = line(&report, P99);
        assert!(passed && text.contains("100 changes"), "{text}");
        let hotplug = fast
            + &at_us(200, 0, &format!("{TURN} held_us=400000 refused=false"))
            + &at_us(201, 0, &format!("{TURN} held_us=400000 refused=false"));
        let report = row(&run("s11-outputs", &hotplug, records, ""), S11Row::Outputs);
        let (passed, text) = line(&report, P99);
        assert!(!passed && text.contains("102 changes"), "{text}");
    }

    /// s11-power: the outside's off is not lit by a key, the idle's is; the watch's modes in
    /// turn.
    #[test]
    fn s11_power_keeps_the_outsides_off_through_input() {
        let ask = |c: &str, r: &str, p: &str| {
            format!(
                "INFO kokewm_core::app::tty::power: the output's power is asked connector={c} \
                 reason=\"{r}\" power={p}"
            )
        };
        let good = at(10, &ask("DP-4", "external", "Off"))
            + &at(20, &ask("DP-4", "explicit", "On"))
            + &at(40, &ask("DP-2", "idle", "Off"))
            + &at(41, &ask("DP-2", "input", "On"));
        let watch = "{\"t\":1,\"event\":\"mode\",\"mode\":\"on\"}\n{\"t\":2,\"event\":\"mode\",\"mode\":\"off\"}\n{\"t\":3,\"event\":\"mode\",\"mode\":\"on\"}\n";
        let records = watches(&[("watch-power.jsonl", watch)]);
        let report = row(&run("s11-power", &good, records.clone(), ""), S11Row::Power);
        assert!(report.passed(), "{report}");
        let lit = at(10, &ask("DP-4", "external", "Off")) + &at(12, &ask("DP-4", "input", "On"));
        let report = row(&run("s11-power", &lit, records, ""), S11Row::Power);
        assert!(!line(&report, "DP-4 off by the outside").0, "{report}");
    }

    /// s11-events: the unread subscriber lagged and synced, its seq in order (by one, but at a
    /// lag by one and the events it lost, as koke-ipc's stream says it); a gap fails it, and so
    /// does a lag whose seq is not its count; kokectl events' stream in order without a lag;
    /// every window churned.
    #[test]
    fn s11_events_needs_a_lag_a_snapshot_and_whole_streams() {
        let subscriber = "{\"t\":1,\"event\":\"reading\"}\n\
             {\"t\":2,\"seq\":1,\"event\":\"sync\",\"bytes\":100}\n\
             {\"t\":2,\"seq\":2,\"event\":\"toplevel_changed\",\"bytes\":90}\n\
             {\"t\":2,\"seq\":9003,\"lagged\":9000,\"bytes\":20}\n\
             {\"t\":2,\"seq\":9004,\"event\":\"sync_chunk\",\"index\":0,\"last\":true,\"bytes\":900}\n\
             {\"t\":2,\"seq\":9005,\"event\":\"focus\",\"bytes\":40}\n";
        let events = "{\"seq\":1,\"event\":\"sync\"}\n{\"seq\":2,\"event\":\"focus\"}\n";
        let churn =
            "{\"t\":1,\"mapped\":0,\"unmapped\":0}\n{\"t\":9,\"mapped\":4000,\"unmapped\":4000}\n";
        let records = |subscriber: &str| {
            watches(&[
                ("subscriber.jsonl", subscriber),
                ("events.jsonl", events),
                ("churn.jsonl", churn),
            ])
        };
        let report = row(
            &run("s11-events", "", records(subscriber), ""),
            S11Row::Events,
        );
        assert!(report.passed(), "{report}");
        for gap in [
            subscriber.replace("\"seq\":9005", "\"seq\":9007"),
            subscriber.replace("\"lagged\":9000", "\"lagged\":8000"),
        ] {
            let report = row(&run("s11-events", "", records(&gap), ""), S11Row::Events);
            let (passed, text) = line(&report, "its lines whole JSON");
            assert!(!passed && text.ends_with("1 gaps"), "{text}");
        }
        let unsynced = subscriber.replace("\"sync_chunk\"", "\"focus\"");
        let report = row(
            &run("s11-events", "", records(&unsynced), ""),
            S11Row::Events,
        );
        assert!(!line(&report, "the unread subscriber lagged").0);
    }

    /// CP-M6-R R4-7: after a lag the snapshot is whole (one `sync`, or chunks from index 0 on
    /// in order to the one marked `last`, nothing between them); the stream must not end by
    /// kokeWM closing it, nor with a line cut. A recording without the end (the frozen tree's
    /// client) is judged on its lines, its end noted as not checked.
    #[test]
    fn s11_events_needs_a_whole_snapshot_and_its_stream_kept() {
        let head = "{\"t\":1,\"event\":\"reading\"}\n\
             {\"t\":2,\"seq\":1,\"event\":\"sync\",\"bytes\":100}\n\
             {\"t\":2,\"seq\":4,\"lagged\":2,\"bytes\":20}\n";
        let chunk = |seq: u32, index: u32, last: bool| {
            format!(
                "{{\"t\":2,\"seq\":{seq},\"event\":\"sync_chunk\",\"index\":{index},\"last\":{last},\"bytes\":900}}\n"
            )
        };
        let focus =
            |seq: u32| format!("{{\"t\":2,\"seq\":{seq},\"event\":\"focus\",\"bytes\":40}}\n");
        let end = |how: &str, partial: u32| {
            format!(
                "{{\"t\":9,\"event\":\"ended\",\"how\":\"{how}\",\"partial_bytes\":{partial}}}\n"
            )
        };
        let events = "{\"seq\":1,\"event\":\"sync\"}\n{\"seq\":2,\"event\":\"focus\"}\n";
        let churn =
            "{\"t\":1,\"mapped\":0,\"unmapped\":0}\n{\"t\":9,\"mapped\":4000,\"unmapped\":4000}\n";
        let judged = |subscriber: &str| {
            let records = watches(&[
                ("subscriber.jsonl", subscriber),
                ("events.jsonl", events),
                ("churn.jsonl", churn),
            ]);
            row(&run("s11-events", "", records, ""), S11Row::Events)
        };
        const SNAPSHOT: &str = "the unread subscriber lagged";
        const ENDED: &str = "the subscriber's stream was not closed by kokeWM";
        let whole = format!(
            "{head}{}{}{}{}",
            chunk(5, 0, false),
            chunk(6, 1, false),
            chunk(7, 2, true),
            focus(8)
        );
        let report = judged(&(whole.clone() + &end("quiet", 0)));
        assert!(report.passed(), "{report}");
        assert!(line(&report, ENDED).0, "{report}");

        for (cut, why) in [
            (
                format!("{head}{}{}", chunk(5, 0, false), focus(6)),
                "the first chunk alone",
            ),
            (
                format!("{head}{}{}", chunk(5, 0, false), chunk(6, 2, true)),
                "an index skipped",
            ),
            (
                format!(
                    "{head}{}{}{}",
                    chunk(5, 0, false),
                    focus(6),
                    chunk(7, 1, true)
                ),
                "an event between the chunks",
            ),
            (format!("{head}{}", chunk(5, 1, true)), "no index 0"),
        ] {
            let report = judged(&(cut + &end("quiet", 0)));
            assert!(!line(&report, SNAPSHOT).0, "{why}: {report}");
        }

        for (how, partial) in [("eof", 0), ("quiet", 37), ("eof", 12)] {
            let report = judged(&(whole.clone() + &end(how, partial)));
            let (passed, text) = line(&report, ENDED);
            assert!(!passed && text.contains(how), "{how} {partial}: {text}");
        }
        assert!(line(&judged(&(whole.clone() + &end("time", 0))), ENDED).0);

        let report = judged(&whole);
        assert!(report.passed(), "{report}");
        let (_, text) = line(&report, ENDED);
        assert!(text.contains("not checked"), "{text}");
    }

    /// The lines of `report` that failed.
    fn failures(report: &Report) -> Vec<String> {
        report
            .to_string()
            .lines()
            .skip(1)
            .filter(|l| l.starts_with("FAIL"))
            .map(str::to_owned)
            .collect()
    }

    /// The marks of s11-screenshot's helper for each portal call of the runbook in its order,
    /// with DP-2's HDR switched on around the pick named hdr alone (`hdr on|off`).
    fn screenshot_marks() -> String {
        let mut marks = String::new();
        for (name, start, end) in [
            ("area", 10, 14),
            ("window", 15, 19),
            ("screen", 20, 24),
            ("pick", 25, 29),
            ("lock", 30, 35),
        ] {
            marks += &format!(
                "2026-10-22T01:00:{start:02}.000000Z portal {name} start\n\
                 2026-10-22T01:00:{end:02}.000000Z portal {name} end exit=0\n"
            );
        }
        marks
            + "2026-10-22T01:00:40.000000Z hdr on start\n\
               2026-10-22T01:00:44.000000Z hdr on end exit=0\n\
               2026-10-22T01:00:45.000000Z portal hdr start\n\
               2026-10-22T01:00:50.000000Z portal hdr end exit=0\n\
               2026-10-22T01:00:51.000000Z hdr off start\n\
               2026-10-22T01:00:55.000000Z hdr off end exit=0\n\
               2026-10-22T01:00:56.000000Z portal cancel start\n"
    }

    /// kokeWM's lines of s11-screenshot's pictures answered (an area across DP-2 at 1.5 and
    /// DP-4 at 1, a window on DP-2, the screen) and colors picked (on DP-2 in SDR, then in
    /// HDR, the same SDR value), each within its call's marks ([`screenshot_marks`]).
    fn screenshot_writers() -> String {
        let picture = |s, id, size: &str, logical: &str, outputs: &str| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::screenshot::pick: a pick's picture is answered \
                     id={id} {size} logical={logical} outputs={outputs}"
                ),
            )
        };
        let color = |s, id, hdr| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::screenshot::color: a color is picked id={id} \
                     output=DP-2 hdr={hdr} color=[0.2, 0.4, 0.6]"
                ),
            )
        };
        let start = |s, id, kind: &str| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::screenshot::pick: a pick starts id={id} kind={kind}"
                ),
            )
        };
        start(11, 1, "Screenshot")
            + &start(16, 2, "Screenshot")
            + &start(21, 3, "Screenshot")
            + &start(26, 4, "Color")
            + &start(31, 5, "Screenshot")
            + &start(46, 6, "Color")
            + &picture(
                12,
                1,
                "width=1200 height=600 scale=1.5",
                "800x400",
                "DP-2@1.5,DP-4@1",
            )
            + &picture(
                17,
                2,
                "width=964 height=616 scale=1.5",
                "643x411",
                "DP-2@1.5",
            )
            + &picture(
                22,
                3,
                "width=5440 height=1620 scale=1.5",
                "3627x1080",
                "DP-2@1.5,DP-4@1",
            )
            + &color(27, 4, false)
            + &color(47, 6, true)
    }

    /// s11-screenshot (m6-plan 7.2): the test client's call of the portal stays on the bus;
    /// every call of the runbook is recorded (area, window, screen, pick, lock, cancel), each
    /// answered once but the one stopped by Ctrl+C (none); the three pictures answered with
    /// one, the pick a color of its own call, and the call the lock interrupted answered
    /// cancelled (xdp-gnome answers kokeWM's cancel with 2) with kokeWM's pick ended by the
    /// lock; with kokeWM's lines of the pictures answered and the colors picked
    /// ([`screenshot_writers`]), the row passes.
    #[test]
    fn s11_screenshot_needs_each_call_answered_once_and_the_cancel_unanswered() {
        let build = format!("{{\"build\":\"{BUILD}\"}}\n");
        let called = |method: &str| {
            format!(
                "{build}{{\"t\":5,\"event\":\"called\",\"method\":\"{method}\",\"handle_as_asked\":true}}\n"
            )
        };
        let answered = |method: &str, answer: &str| {
            format!(
                "{}{{\"t\":9,\"event\":\"response\",{answer}}}\n",
                called(method)
            )
        };
        let shot = answered("Screenshot", r#""response":0,"uri":true"#);
        let pick = answered(
            "PickColor",
            r#""response":0,"uri":false,"color":[0.2,0.4,0.6]"#,
        );
        let cancelled = answered("Screenshot", r#""response":2,"uri":false"#);
        let calls = |cancel: String, lock: String| {
            vec![
                ("portal-area.jsonl".to_owned(), shot.clone()),
                ("portal-window.jsonl".to_owned(), shot.clone()),
                ("portal-screen.jsonl".to_owned(), shot.clone()),
                ("portal-pick.jsonl".to_owned(), pick.clone()),
                ("portal-hdr.jsonl".to_owned(), pick.clone()),
                ("portal-lock.jsonl".to_owned(), lock),
                ("portal-cancel.jsonl".to_owned(), cancel),
            ]
        };
        // DP-2's HDR on for the pick named hdr alone (the helper's `hdr on|off`).
        let hdr_marks = &screenshot_marks();
        let hdr_kokectl = "2026-10-22T01:00:44.000000Z exit=0 kokectl output DP-2 hdr on\n\
             2026-10-22T01:00:55.000000Z exit=0 kokectl output DP-2 hdr off\n";
        let ended_by_lock = at(
            33,
            "INFO kokewm_core::app::screenshot::pick: a pick ends id=5 kind=Screenshot \
             ending=Aborted(Lock) phase=Active",
        ) + &screenshot_writers();
        let switched = |log: &str, records: Vec<(String, String)>, marks: &str| {
            let mut files = run("s11-screenshot", log, records, marks);
            files.kokectl_log = Some(hdr_kokectl.to_owned());
            row(&files, S11Row::Screenshot)
        };
        let screenshot =
            |log: &str, records: Vec<(String, String)>| switched(log, records, hdr_marks);
        let report = screenshot(
            &ended_by_lock,
            calls(called("Screenshot"), cancelled.clone()),
        );
        assert!(failures(&report).is_empty(), "{report}");
        assert!(line(&report, "PickColor answered a color").0, "{report}");
        assert!(
            line(
                &report,
                "the pick on DP-2 in HDR made while DP-2 was switched"
            )
            .0,
            "{report}"
        );
        assert!(report.passed(), "{report}");
        // A call of the runbook not recorded fails: the cancel (Ctrl+C skipped, or the
        // client never started), or a picture's.
        for gone in [
            "portal-cancel.jsonl",
            "portal-area.jsonl",
            "portal-hdr.jsonl",
        ] {
            let mut records = calls(called("Screenshot"), cancelled.clone());
            records.retain(|(n, _)| n != gone);
            let report = screenshot(&ended_by_lock, records);
            let (passed, text) = line(&report, "each portal call of the runbook");
            assert!(!passed && text.contains("not recorded"), "{gone}: {report}");
        }
        // The cancel answered (its caller did not leave) and the lock's call a picture: both
        // fail.
        let report = screenshot(&ended_by_lock, calls(cancelled.clone(), shot.clone()));
        let (passed, text) = line(&report, "each portal call of the runbook");
        assert!(!passed && text.contains("cancel"), "{report}");
        assert!(
            !line(&report, "the call the lock interrupted").0,
            "{report}"
        );
        // The lock's call answered non-zero but no pick of kokeWM's ended by the lock: a
        // failed capture, not the lock's cancel.
        let report = screenshot("", calls(called("Screenshot"), cancelled.clone()));
        let (passed, text) = line(&report, "the call the lock interrupted");
        assert!(
            !passed && text.contains("ended by the lock false"),
            "{report}"
        );
        // A picture's call answered 2 (the portal's failure) fails.
        let mut records = calls(called("Screenshot"), cancelled.clone());
        records[1].1 = cancelled.clone();
        let report = screenshot(&ended_by_lock, records);
        let (passed, text) = line(&report, "the pictures' calls answered a picture");
        assert!(!passed && text.contains("window 2"), "{report}");
        // The color only on another call's answer fails: the pick's own answer counts.
        let mut records = calls(called("Screenshot"), cancelled.clone());
        records[3].1 = answered("PickColor", r#""response":0,"uri":false"#);
        records[0].1 = answered(
            "Screenshot",
            r#""response":0,"uri":true,"color":[1.0,0.5,0.0]"#,
        );
        let report = screenshot(&ended_by_lock, records);
        assert!(!line(&report, "PickColor answered a color").0, "{report}");
        // The HDR pick made after DP-2 went back to SDR, or with no switch, fails.
        let late = screenshot_marks()
            .replace(
                "01:00:45.000000Z portal hdr start",
                "01:00:56.000000Z portal hdr start",
            )
            .replace(
                "01:00:50.000000Z portal hdr end",
                "01:00:57.000000Z portal hdr end",
            );
        let unswitched = screenshot_marks()
            .lines()
            .filter(|l| !l.contains(" hdr o"))
            .map(|l| format!("{l}\n"))
            .collect::<String>();
        for marks in [late.as_str(), unswitched.as_str()] {
            let report = switched(
                &ended_by_lock,
                calls(called("Screenshot"), cancelled.clone()),
                marks,
            );
            assert!(
                !line(
                    &report,
                    "the pick on DP-2 in HDR made while DP-2 was switched"
                )
                .0,
                "{report}"
            );
        }
        // A call answered twice fails.
        let mut twice = calls(called("Screenshot"), cancelled.clone());
        twice[0].1 += "{\"t\":10,\"event\":\"response\",\"response\":0,\"uri\":true}\n";
        let report = screenshot(&ended_by_lock, twice);
        assert!(
            !line(&report, "each portal call of the runbook").0,
            "{report}"
        );
    }

    /// s11-screenshot (m6-s11 2.1, m6-plan 3 の 56 and 7.2): kokeWM's lines judge each picture's
    /// size (one `a pick's picture is answered` within each picture's call: the largest scale
    /// of the outputs under its area, each side the logical one at it with a half rounded
    /// down; the area's across two outputs) and the HDR pick's SDR value (one `a color is
    /// picked` within the pick's call and the HDR pick's: DP-2, not HDR then HDR, each the
    /// color its call answered, the HDR one within one code of the SDR one). A wrong size or
    /// scale, an area on one output, a pick not on DP-2 or not in HDR, a color off by two
    /// codes or not the one answered, and a line twice fail; a log without the lines (a build
    /// without their writers) fails naming them.
    #[test]
    fn s11_screenshot_judges_the_pictures_sizes_and_the_hdr_picks_sdr_value() {
        let build = format!("{{\"build\":\"{BUILD}\"}}\n");
        let record = |method: &str, answer: &str| {
            format!(
                "{build}{{\"t\":5,\"event\":\"called\",\"method\":\"{method}\",\
                 \"handle_as_asked\":true}}\n{{\"t\":9,\"event\":\"response\",{answer}}}\n"
            )
        };
        let shot = record("Screenshot", r#""response":0,"uri":true"#);
        let colored = |color: &str| {
            record(
                "PickColor",
                &format!(r#""response":0,"uri":false,"color":{color}"#),
            )
        };
        let records = |hdr_color: &str| {
            vec![
                ("portal-area.jsonl".to_owned(), shot.clone()),
                ("portal-window.jsonl".to_owned(), shot.clone()),
                ("portal-screen.jsonl".to_owned(), shot.clone()),
                ("portal-pick.jsonl".to_owned(), colored("[0.2,0.4,0.6]")),
                ("portal-hdr.jsonl".to_owned(), colored(hdr_color)),
                (
                    "portal-lock.jsonl".to_owned(),
                    record("Screenshot", r#""response":2,"uri":false"#),
                ),
                (
                    "portal-cancel.jsonl".to_owned(),
                    format!(
                        "{build}{{\"t\":5,\"event\":\"called\",\"method\":\"Screenshot\",\
                         \"handle_as_asked\":true}}\n"
                    ),
                ),
            ]
        };
        let lock = at(
            33,
            "INFO kokewm_core::app::screenshot::pick: a pick ends id=5 kind=Screenshot \
             ending=Aborted(Lock) phase=Active",
        );
        let report_of = |writers: &str, hdr_color: &str| {
            let mut files = run(
                "s11-screenshot",
                &(lock.clone() + writers),
                records(hdr_color),
                &screenshot_marks(),
            );
            files.kokectl_log = Some(
                "2026-10-22T01:00:44.000000Z exit=0 kokectl output DP-2 hdr on\n\
                 2026-10-22T01:00:55.000000Z exit=0 kokectl output DP-2 hdr off\n"
                    .to_owned(),
            );
            row(&files, S11Row::Screenshot)
        };
        const SIZES: &str = "the pictures' sizes as 3 の 56 makes them";
        const SDR: &str = "the PickColor on DP-2 in HDR answered the SDR value";
        let writers = screenshot_writers();
        let report = report_of(&writers, "[0.2,0.4,0.6]");
        assert!(report.passed(), "{report}");
        let (_, text) = line(&report, SIZES);
        assert!(
            text.contains("area 1200x600 at 1.5 over DP-2@1.5,DP-4@1"),
            "{report}"
        );

        // The pictures: a side off by one, a scale not the largest of the outputs under the
        // area, an area on one output, and a call with two pictures fail.
        for (wrong, why) in [
            (
                writers.replace("width=1200 height=600", "width=1201 height=600"),
                "area 1201x600 at 1.5",
            ),
            (
                writers.replace(
                    "width=1200 height=600 scale=1.5",
                    "width=800 height=400 scale=1",
                ),
                "area 800x400 at 1 over DP-2@1.5,DP-4@1 (3 の 56: 1200x600 at 1.5)",
            ),
            (
                writers.replace(
                    "logical=800x400 outputs=DP-2@1.5,DP-4@1",
                    "logical=800x400 outputs=DP-2@1.5",
                ),
                "area over one output",
            ),
            (
                writers.clone()
                    + &at(
                        18,
                        "INFO kokewm_core::app::screenshot::pick: a pick's picture is answered \
                         id=2 width=964 height=616 scale=1.5 logical=643x411 outputs=DP-2@1.5",
                    ),
                "window 2 pictures",
            ),
        ] {
            let report = report_of(&wrong, "[0.2,0.4,0.6]");
            let (passed, text) = line(&report, SIZES);
            assert!(!passed && text.contains(why), "{why}: {report}");
            assert!(line(&report, SDR).0, "{why}: {report}");
        }

        // The colors: the HDR pick told not in HDR, on another output, two codes off the SDR
        // value (its call's answer the same), and a line whose color is not its call's answer
        // fail.
        let hdr_line = "output=DP-2 hdr=true color=[0.2, 0.4, 0.6]";
        let off = "[0.20784313725490197, 0.4, 0.6]";
        for (wrong, hdr_color, why) in [
            (
                writers.replace(hdr_line, "output=DP-2 hdr=false color=[0.2, 0.4, 0.6]"),
                "[0.2,0.4,0.6]",
                "hdr DP-2 hdr false",
            ),
            (
                writers.replace(hdr_line, "output=DP-4 hdr=true color=[0.2, 0.4, 0.6]"),
                "[0.2,0.4,0.6]",
                "hdr DP-4 hdr true",
            ),
            (
                writers.replace(hdr_line, &format!("output=DP-2 hdr=true color={off}")),
                "[0.20784313725490197,0.4,0.6]",
                "2 codes off",
            ),
            (
                writers.clone(),
                "[0.20784313725490197,0.4,0.6]",
                "not its call's answer",
            ),
        ] {
            let report = report_of(&wrong, hdr_color);
            let (passed, text) = line(&report, SDR);
            assert!(!passed && text.contains(why), "{why}: {report}");
            assert!(line(&report, SIZES).0, "{why}: {report}");
        }

        // A log without the writers' lines (a build without them) fails each, naming the
        // line it lacks.
        let report = report_of("", "[0.2,0.4,0.6]");
        let (passed, text) = line(&report, SIZES);
        assert!(
            !passed && text.contains("no `a pick's picture is answered`"),
            "{report}"
        );
        let (passed, text) = line(&report, SDR);
        assert!(
            !passed && text.contains("no `a color is picked`"),
            "{report}"
        );
    }

    /// CP-M6-R R1-2: a call's picture or color is kokeWM's line of the pick that started within
    /// the call (one `a pick starts` of its kind between its marks), found by that pick's id in
    /// the run's log however late the line came (after the call's end mark, inside the next
    /// call's). No start, two starts, a start of another kind, or two lines of the pick fail.
    #[test]
    fn s11_screenshot_finds_each_calls_line_by_its_picks_id() {
        let build = format!("{{\"build\":\"{BUILD}\"}}\n");
        let record = |method: &str, answer: &str| {
            format!(
                "{build}{{\"t\":5,\"event\":\"called\",\"method\":\"{method}\",\
                 \"handle_as_asked\":true}}\n{{\"t\":9,\"event\":\"response\",{answer}}}\n"
            )
        };
        let shot = record("Screenshot", r#""response":0,"uri":true"#);
        let pick = record(
            "PickColor",
            r#""response":0,"uri":false,"color":[0.2,0.4,0.6]"#,
        );
        let records = vec![
            ("portal-area.jsonl".to_owned(), shot.clone()),
            ("portal-window.jsonl".to_owned(), shot.clone()),
            ("portal-screen.jsonl".to_owned(), shot.clone()),
            ("portal-pick.jsonl".to_owned(), pick.clone()),
            ("portal-hdr.jsonl".to_owned(), pick),
            (
                "portal-lock.jsonl".to_owned(),
                record("Screenshot", r#""response":2,"uri":false"#),
            ),
            (
                "portal-cancel.jsonl".to_owned(),
                format!(
                    "{build}{{\"t\":5,\"event\":\"called\",\"method\":\"Screenshot\",\
                     \"handle_as_asked\":true}}\n"
                ),
            ),
        ];
        let lock = at(
            33,
            "INFO kokewm_core::app::screenshot::pick: a pick ends id=5 kind=Screenshot \
             ending=Aborted(Lock) phase=Active",
        );
        let report_of = |writers: &str| {
            let mut files = run(
                "s11-screenshot",
                &(lock.clone() + writers),
                records.clone(),
                &screenshot_marks(),
            );
            files.kokectl_log = Some(
                "2026-10-22T01:00:44.000000Z exit=0 kokectl output DP-2 hdr on\n\
                 2026-10-22T01:00:55.000000Z exit=0 kokectl output DP-2 hdr off\n"
                    .to_owned(),
            );
            row(&files, S11Row::Screenshot)
        };
        const SIZES: &str = "the pictures' sizes as 3 の 56 makes them";
        const SDR: &str = "the PickColor on DP-2 in HDR answered the SDR value";
        let writers = screenshot_writers();
        // The window's picture after its call's end mark (19 s), inside the screen's (20–24 s);
        // the pick's color after its end (29 s), outside every call.
        let late = writers
            .replace(
                "2026-10-22T01:00:17.000000Z  INFO kokewm_core::app::screenshot::pick: a pick's picture",
                "2026-10-22T01:00:21.500000Z  INFO kokewm_core::app::screenshot::pick: a pick's picture",
            )
            .replace(
                "2026-10-22T01:00:27.000000Z  INFO kokewm_core::app::screenshot::color",
                "2026-10-22T01:00:29.500000Z  INFO kokewm_core::app::screenshot::color",
            );
        assert_ne!(late, writers);
        let report = report_of(&late);
        assert!(report.passed(), "{report}");

        let start = |s: u32, id: u32, kind: &str| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::screenshot::pick: a pick starts id={id} kind={kind}"
                ),
            )
        };
        let picture2 = "INFO kokewm_core::app::screenshot::pick: a pick's picture is answered \
                        id=2 width=964 height=616 scale=1.5 logical=643x411 outputs=DP-2@1.5";
        for (wrong, check, why) in [
            (
                writers.replace(&start(16, 2, "Screenshot"), ""),
                SIZES,
                "window no pick started",
            ),
            (
                writers.clone() + &start(17, 7, "Screenshot"),
                SIZES,
                "window 2 picks started",
            ),
            (
                writers.replace(&start(16, 2, "Screenshot"), &start(16, 2, "Color")),
                SIZES,
                "window a pick of kind Color",
            ),
            (
                writers.clone() + &at(40, picture2),
                SIZES,
                "window 2 pictures",
            ),
            (
                writers.replace(&start(26, 4, "Color"), &start(26, 4, "Screenshot")),
                SDR,
                "pick a pick of kind Screenshot",
            ),
        ] {
            let report = report_of(&wrong);
            let (passed, text) = line(&report, check);
            assert!(!passed && text.contains(why), "{why}: {report}");
        }
    }

    /// s11-edges: the windows on DP-4 when its cable is pulled each go to another output
    /// while it is out; one that only leaves it, or none on DP-4, fails; the configurations
    /// cancelled and failed meanwhile are counted.
    #[test]
    fn s11_edges_needs_the_unplugged_outputs_windows_moved() {
        let marks = "2026-10-22T01:00:30.000000Z unplug start\n\
                     2026-10-22T01:00:45.000000Z unplug end\n";
        let before = "{\"t\":5000,\"event\":\"output_enter\",\"handle\":1,\"output\":\"DP-4\"}\n\
             {\"t\":5000,\"event\":\"output_enter\",\"handle\":2,\"output\":\"DP-2\"}\n";
        let moved = format!(
            "{before}{{\"t\":32000,\"event\":\"output_enter\",\"handle\":1,\"output\":\"DP-2\"}}\n\
             {{\"t\":32000,\"event\":\"output_leave\",\"handle\":1,\"output\":\"DP-4\"}}\n\
             {{\"t\":47000,\"event\":\"output_enter\",\"handle\":1,\"output\":\"DP-4\"}}\n"
        );
        let answered = |s: u32, answer: &str| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::output_management: an output configuration was \
                     answered kind=Apply answer={answer}"
                ),
            )
        };
        let log = answered(31, "Cancelled") + &answered(33, "Failed") + &answered(50, "Succeeded");
        let edges = |toplevels: &str| {
            let files = run(
                "s11-edges",
                &log,
                watches(&[("watch-toplevels.jsonl", toplevels)]),
                marks,
            );
            row(&files, S11Row::Edges)
        };
        let report = edges(&moved);
        let (passed, text) = line(&report, "the windows on DP-4 at the unplug went to another");
        assert!(passed && text.ends_with("1 of 1"), "{report}");
        let (_, text) = line(&report, "output configurations answered across the edges");
        assert!(text.ends_with("cancelled 1, failed 1"), "{report}");

        let left_only = format!(
            "{before}{{\"t\":32000,\"event\":\"output_leave\",\"handle\":1,\"output\":\"DP-4\"}}\n"
        );
        let report = edges(&left_only);
        let (passed, text) = line(&report, "the windows on DP-4 at the unplug went to another");
        assert!(!passed && text.contains("0 of 1; not moved: 1"), "{report}");
        let none = "{\"t\":5000,\"event\":\"output_enter\",\"handle\":2,\"output\":\"DP-2\"}\n";
        let report = edges(none);
        let (passed, text) = line(&report, "the windows on DP-4 at the unplug went to another");
        assert!(!passed && text.ends_with("0 of 0"), "{report}");
    }

    /// CP-M6-R R4-5: the windows on DP-4 at the unplug are fixed then; one closed before it
    /// moved stays counted (kokeWM dropping a client at the unplug is not a move), and the
    /// failure names the handles that did not move.
    #[test]
    fn s11_edges_keeps_a_closed_window_counted() {
        let marks = "2026-10-22T01:00:30.000000Z unplug start\n\
                     2026-10-22T01:00:45.000000Z unplug end\n";
        let toplevels = "{\"t\":5000,\"event\":\"output_enter\",\"handle\":1,\"output\":\"DP-4\"}\n\
             {\"t\":5000,\"event\":\"output_enter\",\"handle\":2,\"output\":\"DP-4\"}\n\
             {\"t\":32000,\"event\":\"closed\",\"handle\":2}\n\
             {\"t\":32000,\"event\":\"output_enter\",\"handle\":1,\"output\":\"DP-2\"}\n\
             {\"t\":32000,\"event\":\"output_leave\",\"handle\":1,\"output\":\"DP-4\"}\n";
        let files = run(
            "s11-edges",
            "",
            watches(&[("watch-toplevels.jsonl", toplevels)]),
            marks,
        );
        let report = row(&files, S11Row::Edges);
        let (passed, text) = line(&report, "the windows on DP-4 at the unplug went to another");
        assert!(
            !passed && text.contains("1 of 2") && text.contains("not moved: 2"),
            "{text}"
        );
    }

    /// s11-edges (the audit before S11): the census before the edges and the last compared in
    /// the holds' kinds (none above the start's; the pools' idle lists not counted), one GPU
    /// device in the last; DP-4's head finished and a new one told, and its workspace group
    /// left and back, in the watches. A run with one census, a held kind grown, a hotplug
    /// whose head or group did not come back, fails.
    #[test]
    fn s11_edges_needs_the_census_back_and_dp4_back_in_the_watches() {
        const CENSUS: &str = "clients 5 0\napp.scanout_holds 0 0\ngpu.devices 1 0\n\
                              gpu.image.scene 6 9000\ngpu.pipeline 12 0\n\
                              gpu.image.pool_idle 2 4000\n";
        let kokectl = |censuses: &[(u32, &str)]| -> String {
            censuses
                .iter()
                .map(|(s, answer)| {
                    let mut text = format!(
                        "2026-10-22T01:{:02}:{:02}.000000Z exit=0 kokectl debug census\n",
                        s / 60,
                        s % 60
                    );
                    for l in answer.lines() {
                        text += &format!("  | {l}\n");
                    }
                    text
                })
                .collect()
        };
        let outputs_back = "{\"t\":1000,\"event\":\"head\",\"head\":1}\n\
             {\"t\":1000,\"event\":\"name\",\"head\":1,\"name\":\"DP-4\"}\n\
             {\"t\":31000,\"event\":\"head_finished\",\"head\":1}\n\
             {\"t\":46000,\"event\":\"head\",\"head\":4}\n\
             {\"t\":46000,\"event\":\"name\",\"head\":4,\"name\":\"DP-4\"}\n";
        let outputs_gone = "{\"t\":1000,\"event\":\"head\",\"head\":1}\n\
             {\"t\":1000,\"event\":\"name\",\"head\":1,\"name\":\"DP-4\"}\n\
             {\"t\":31000,\"event\":\"head_finished\",\"head\":1}\n";
        let group_back = "{\"t\":1000,\"event\":\"group\",\"group\":2}\n\
             {\"t\":1000,\"event\":\"output_enter\",\"group\":2,\"output\":\"DP-4\"}\n\
             {\"t\":31000,\"event\":\"group_removed\",\"group\":2}\n\
             {\"t\":46000,\"event\":\"group\",\"group\":5}\n\
             {\"t\":46000,\"event\":\"output_enter\",\"group\":5,\"output\":\"DP-4\"}\n";
        let group_gone = "{\"t\":1000,\"event\":\"group\",\"group\":2}\n\
             {\"t\":1000,\"event\":\"output_enter\",\"group\":2,\"output\":\"DP-4\"}\n\
             {\"t\":31000,\"event\":\"group_removed\",\"group\":2}\n";
        let marks = "2026-10-22T01:00:10.000000Z lock start\n";
        let recovered = at(
            40,
            "INFO kokewm_core::app::recovery: gpu recovered n=1 outcome=idle",
        );
        let edges = |outputs: &str, workspaces: &str, kokectl: String| {
            let mut files = run(
                "s11-edges",
                &recovered,
                watches(&[
                    ("watch-outputs.jsonl", outputs),
                    ("watch-workspaces.jsonl", workspaces),
                ]),
                marks,
            );
            files.kokectl_log = Some(kokectl);
            row(&files, S11Row::Edges)
        };
        const KEPT: &str = "the census of the holds as before the edges";
        const HOTPLUG: &str = "the watches told DP-4's hotplug";
        let rebuilt = CENSUS
            .replace("gpu.pipeline 12 0", "gpu.pipeline 9 0")
            .replace("gpu.image.pool_idle 2 4000", "gpu.image.pool_idle 3 6000");
        let report = edges(
            outputs_back,
            group_back,
            kokectl(&[(5, CENSUS), (90, &rebuilt)]),
        );
        let (passed, text) = line(&report, KEPT);
        assert!(passed && text.contains("none above"), "{report}");
        let all = report.to_string();
        assert!(
            all.contains("gpu.pipeline 12 -> 9") && !all.contains("pool_idle"),
            "the kinds below noted, the idle lists not compared: {all}"
        );
        let (passed, text) = line(&report, HOTPLUG);
        assert!(passed, "{text}");
        assert!(line(&report, "one GPU device in the last census").0);

        let grown = CENSUS.replace("gpu.image.scene 6 9000", "gpu.image.scene 7 10500");
        let report = edges(
            outputs_back,
            group_back,
            kokectl(&[(5, CENSUS), (90, &grown)]),
        );
        let (passed, text) = line(&report, KEPT);
        assert!(!passed && text.contains("1 kinds above"), "{report}");
        let report = edges(outputs_back, group_back, kokectl(&[(90, CENSUS)]));
        let (passed, text) = line(&report, KEPT);
        assert!(
            !passed && text.contains("no census before the edges"),
            "{report}"
        );
        // CP-M6-R R4-4: the censuses by when they were taken: both after the last loss, both
        // before the edges, or the last before the last recovery fail, though the holds match.
        for (censuses, why) in [
            (
                &[(50, CENSUS), (90, CENSUS)][..],
                "no census before the edges",
            ),
            (
                &[(2, CENSUS), (5, CENSUS)][..],
                "no census after the last recovery",
            ),
            (
                &[(5, CENSUS), (30, CENSUS)][..],
                "no census after the last recovery",
            ),
        ] {
            let report = edges(outputs_back, group_back, kokectl(censuses));
            let (passed, text) = line(&report, KEPT);
            assert!(!passed && text.contains(why), "{why}: {report}");
        }
        let mut files = run("s11-edges", &recovered, watches(&[]), "");
        files.kokectl_log = Some(kokectl(&[(5, CENSUS), (90, CENSUS)]));
        let (passed, text) = line(&row(&files, S11Row::Edges), KEPT);
        assert!(!passed && text.contains("no mark of the edges"), "{text}");

        for (outputs, workspaces, why) in [
            (outputs_gone, group_back, "a new head false"),
            (outputs_back, group_gone, "came back false"),
        ] {
            let report = edges(outputs, workspaces, kokectl(&[(5, CENSUS), (90, CENSUS)]));
            let (passed, text) = line(&report, HOTPLUG);
            assert!(!passed && text.contains(why), "{why}: {report}");
        }
    }

    // --- The writers made before S11 (m6-s11 2.1; WS). ---

    /// s11-ime: fcitx5's bind named by kokeWM's INFO passes; binds of others alone fail with
    /// their names; a log whose binds name no client (a build without the writer) fails so.
    #[test]
    fn s11_ime_needs_fcitx5s_bind() {
        let bound = |s: u32, comm: &str| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::shell::toplevels::taskbars: a taskbar bound \
                     bar=ManagerId(1) global=zwlr_foreign_toplevel_manager_v1 version=3 pid=42 \
                     comm=\"{comm}\" toplevels=2"
                ),
            )
        };
        let activated = (1..=3)
            .map(|i| {
                format!(
                    "{{\"t\":{},\"event\":\"state\",\"handle\":{i},\"state\":[\"activated\"]}}\n",
                    2000 + i
                )
            })
            .collect::<String>();
        let ime = |log: &str| {
            let files = run(
                "s11-ime",
                log,
                watches(&[("watch-toplevels.jsonl", activated.as_str())]),
                "",
            );
            row(&files, S11Row::Ime)
        };
        let report = ime(&(bound(1, "shell_client") + &bound(5, "fcitx5")));
        assert!(report.passed(), "{report}");
        let (_, text) = line(&report, "fcitx5's connection bound the toplevel manager");
        assert!(text.ends_with("at version 3"), "{text}");
        let report = ime(&bound(1, "shell_client"));
        let (passed, text) = line(&report, "fcitx5's connection bound the toplevel manager");
        assert!(
            !passed && text.ends_with("not fcitx5; bound by shell_client"),
            "{text}"
        );
        let old = at(
            1,
            "DEBUG kokewm_core::app::shell::toplevels::taskbars: a taskbar bound bar=ManagerId(1) \
             toplevels=2",
        );
        let report = ime(&old);
        let (passed, text) = line(&report, "fcitx5's connection bound the toplevel manager");
        assert!(!passed && text.contains("a build without"), "{text}");
    }

    /// The output watch's records of three heads (1 HDMI-A-2, 2 DP-2, 3 DP-4) and their modes,
    /// DP-4 at `scale`, then (at 20 s) DP-4 going and coming back as head 4 in mode `back`
    /// at `back_scale`, and `dp2_sync` told of DP-2 last.
    fn output_watch(back: u64, back_scale: f64, dp2_sync: bool) -> String {
        let mut text = String::new();
        let mut push = |t: u64, fields: &str| text.push_str(&format!("{{\"t\":{t},{fields}}}\n"));
        for (mode, (w, h, r)) in [(1, (1920, 1080, 60000)), (2, (1280, 720, 60000))] {
            push(
                1500,
                &format!("\"event\":\"mode_size\",\"mode\":{mode},\"size\":[{w},{h}]"),
            );
            push(
                1500,
                &format!("\"event\":\"mode_refresh\",\"mode\":{mode},\"refresh\":{r}"),
            );
        }
        for (head, name) in [(1, "HDMI-A-2"), (2, "DP-2"), (3, "DP-4")] {
            push(1500, &format!("\"event\":\"head\",\"head\":{head}"));
            push(
                1500,
                &format!("\"event\":\"name\",\"head\":{head},\"name\":\"{name}\""),
            );
            push(
                1500,
                &format!("\"event\":\"current_mode\",\"head\":{head},\"mode\":1"),
            );
            push(
                1500,
                &format!("\"event\":\"scale\",\"head\":{head},\"scale\":1.0"),
            );
        }
        push(
            1500,
            "\"event\":\"adaptive_sync\",\"head\":2,\"adaptive_sync\":false",
        );
        push(15000, "\"event\":\"scale\",\"head\":3,\"scale\":1.25");
        push(21000, "\"event\":\"head_finished\",\"head\":3");
        push(27000, "\"event\":\"head\",\"head\":4");
        push(27000, "\"event\":\"name\",\"head\":4,\"name\":\"DP-4\"");
        push(
            27000,
            &format!("\"event\":\"current_mode\",\"head\":4,\"mode\":{back}"),
        );
        push(
            27000,
            &format!("\"event\":\"scale\",\"head\":4,\"scale\":{back_scale}"),
        );
        push(
            30000,
            &format!("\"event\":\"adaptive_sync\",\"head\":2,\"adaptive_sync\":{dp2_sync}"),
        );
        text
    }

    /// kokeWM's lines of each head after a change at `s` seconds, DP-4 at `dp4_scale`, DP-2's
    /// colors (shown, wanted, wanted before) and VRR.
    fn heads_after(s: u32, dp4_scale: &str, dp2: (&str, &str, &str), dp2_vrr: &str) -> String {
        let head = |connector: &str,
                    mode: &str,
                    scale: &str,
                    vrr: &str,
                    colors: (&str, &str, &str)| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::tty::heads_change: a head as the heads change left it \
                     connector={connector} heads=3 enabled=true mode={mode} scale={scale} vrr={vrr} \
                     color={} wish={} wish_before={}",
                    colors.0, colors.1, colors.2
                ),
            )
        };
        let sdr = ("sdr", "sdr", "sdr");
        head("HDMI-A-2", "1920x1080@60000", "1", "off", sdr)
            + &head("DP-2", "1920x1080@60000", "1.5", dp2_vrr, dp2)
            + &head("DP-4", "1920x1080@60000", dp4_scale, "off", sdr)
    }

    /// s11-outputs: DP-4 back from its hotplug as the last applied change left it (not as a
    /// later test asked), adaptive sync as applied, the colors wanted kept; each broken in
    /// turn fails, and a log without the writer fails as such.
    #[test]
    fn s11_outputs_judges_the_hotplugs_reapply_the_vrr_and_the_colors() {
        let hdr = ("hdr", "hdr", "hdr");
        let outputs = |log: &str, watch: &str| {
            let records = watches(&[("watch-outputs.jsonl", watch)]);
            row(&run("s11-outputs", log, records, ""), S11Row::Outputs)
        };
        let applied = heads_after(13, "1.25", hdr, "off")
            + &at(
                29,
                "INFO kokewm_core::app::tty::vrr: vrr applied output=DP-2 value=on",
            );
        let report = outputs(&applied, &output_watch(1, 1.25, true));
        for start in [
            "after DP-4's hotplug only the confirmed",
            "adaptive_sync = applied_vrr",
            "the colors wanted kept",
        ] {
            assert!(line(&report, start).0, "{start}: {report}");
        }
        let (_, text) = line(&report, "after DP-4's hotplug only the confirmed");
        assert!(
            text.ends_with("applied 1920x1080@60000 at 1.25, back 1920x1080@60000 at 1.25"),
            "{text}"
        );
        // Back at the scale the dry run asked (1.5), or in another mode: fails.
        for (mode, scale) in [(1, 1.5), (2, 1.25)] {
            let report = outputs(&applied, &output_watch(mode, scale, true));
            assert!(
                !line(&report, "after DP-4's hotplug only the confirmed").0,
                "{report}"
            );
        }
        // The watch told DP-2's adaptive sync off while its VRR was applied on.
        let report = outputs(&applied, &output_watch(1, 1.25, false));
        let (passed, text) = line(&report, "adaptive_sync = applied_vrr");
        assert!(
            !passed && text.ends_with("not as applied: DP-2 told false"),
            "{text}"
        );
        // A change that lost DP-2's HDR wish, or shows it in SDR.
        for dp2 in [("sdr", "sdr", "hdr"), ("sdr", "hdr", "hdr")] {
            let log = heads_after(13, "1.25", dp2, "off");
            let report = outputs(&log, &output_watch(1, 1.25, false));
            let (passed, text) = line(&report, "the colors wanted kept");
            assert!(
                !passed && text.starts_with("the colors wanted kept") && text.contains("DP-2"),
                "{text}"
            );
        }
        // No line of the writer.
        let report = outputs("", &output_watch(1, 1.25, false));
        let (passed, text) = line(&report, "after DP-4's hotplug only the confirmed");
        assert!(
            !passed && text.contains("no line: a build without"),
            "{text}"
        );
    }

    /// s11-edges: the text rasters up again after each loss passes; a loss without its line
    /// fails, and so does a log without the writer's line at all.
    #[test]
    fn s11_edges_needs_the_texts_up_again_after_each_loss() {
        let recovered = |s: u32| {
            at(
                s,
                &format!("INFO kokewm_core::app::recovery: gpu recovered n={s} outcome=idle"),
            )
        };
        let up = |s: u32, rasters: u32| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::ui::text_cache: the decorations' text rasters went up \
                     again after a device rebuild rasters={rasters} dropped=0"
                ),
            )
        };
        let edges = |log: &str| row(&run("s11-edges", log, watches(&[]), ""), S11Row::Edges);
        let start = "the UI's text textures uploaded again after each loss";
        let all =
            recovered(10) + &up(11, 4) + &recovered(20) + &up(21, 4) + &recovered(30) + &up(30, 3);
        let (passed, text) = line(&edges(&all), start);
        assert!(
            passed && text.ends_with("3 of 3, rasters 4, 4, 3"),
            "{text}"
        );
        let missed = recovered(10) + &up(11, 4) + &recovered(20) + &recovered(30) + &up(30, 3);
        let (passed, text) = line(&edges(&missed), start);
        assert!(
            !passed && text.ends_with("2 of 3, rasters 4, none, 3"),
            "{text}"
        );
        let old = recovered(10) + &recovered(20) + &recovered(30);
        let (passed, text) = line(&edges(&old), start);
        assert!(!passed && text.contains("a build without"), "{text}");
    }

    /// s11-cursor: a replacement composited on DP-2 alone (and on DP-2 and DP-4 at their
    /// seam) with each capture of one size and one of its frames during the stretch passes;
    /// three outputs at once, a second size of frames (the replacement's picture in the
    /// metadata mode) or no capture fail; a log without the writer fails as such.
    #[test]
    fn s11_cursor_judges_the_replacement_and_the_metadata_mode() {
        let path = |s: u32, output: &str, cursor: &str| {
            at(
                s,
                &format!(
                    "INFO kokewm_core::app::cursor::path: the output's cursor path changed \
                     output={output} cursor={cursor}"
                ),
            )
        };
        let frame = |t: u64, size: u32| {
            format!(
                "{{\"t\":{t},\"output\":\"DP-2\",\"event\":\"cursor\",\"size\":[{size},{size}],\
                 \"hotspot\":[4,4],\"digest\":\"{t:016x}\"}}\n"
            )
        };
        let stretch = path(1, "HDMI-A-2", "hidden")
            + &path(1, "DP-4", "hidden")
            + &path(2, "DP-2", "plane")
            + &path(10, "DP-2", "composited:Decorated")
            + &path(14, "DP-4", "composited:Decorated")
            + &path(15, "DP-4", "hidden");
        let replaced = stretch.clone() + &path(20, "DP-2", "plane");
        let cursor = |log: &str, capture: Option<String>| {
            let mut extra = Vec::new();
            if let Some(capture) = &capture {
                extra.push(("cursor-DP-2.jsonl", capture.as_str()));
            }
            row(&run("s11-cursor", log, watches(&extra), ""), S11Row::Cursor)
        };
        let plain = format!("{{\"build\":\"{BUILD}\"}}\n") + &frame(3000, 36) + &frame(11100, 36);
        let report = cursor(&replaced, Some(plain.clone()));
        for start in [
            "only the outputs under a replacing cursor composite it",
            "the metadata mode tells the plain cursor alone",
        ] {
            assert!(line(&report, start).0, "{start}: {report}");
        }
        let all_three = stretch
            + &path(16, "HDMI-A-2", "composited:Decorated")
            + &path(16, "DP-4", "composited:Decorated")
            + &path(20, "DP-2", "plane");
        let (passed, text) = line(&cursor(&all_three, Some(plain.clone())), "only the outputs");
        assert!(
            !passed && text.contains("at most 3 outputs at once"),
            "{text}"
        );
        let picture = plain.clone() + &frame(11200, 17);
        let (passed, text) = line(&cursor(&replaced, Some(picture)), "the metadata mode");
        assert!(
            !passed && text.ends_with("DP-2: 2 sizes of frames"),
            "{text}"
        );
        let outside = format!("{{\"build\":\"{BUILD}\"}}\n") + &frame(3000, 36) + &frame(30000, 36);
        let (passed, text) = line(&cursor(&replaced, Some(outside)), "the metadata mode");
        assert!(
            !passed && text.ends_with("no frame during a replacement on its output"),
            "{text}"
        );
        let (passed, text) = line(&cursor(&replaced, None), "the metadata mode");
        assert!(
            !passed && text.contains("no capture of the cursor as metadata"),
            "{text}"
        );
        let (passed, text) = line(&cursor("", Some(plain)), "only the outputs");
        assert!(!passed && text.contains("a build without"), "{text}");
    }

    /// s11-decor's other numbers are this build's (`ui::tests` holds the insets' declaration's):
    /// debug ui kept, the frames stopped when still.
    #[test]
    fn s11_decor_keeps_debug_ui_and_stops_its_frames_when_still() {
        let ui = "2026-10-22T01:00:10.000000Z exit=0 kokectl debug ui\n  | window 1\n";
        let mut files = run(
            "s11-decor",
            "",
            watches(&[("ui.txt", "window 1\n")]),
            "2026-10-22T01:00:20.000000Z still start\n2026-10-22T01:00:25.000000Z still end\n",
        );
        files.kokectl_log = Some(ui.to_owned());
        files.stats = Some(String::new());
        let report = row(&files, S11Row::Decor);
        assert!(
            line(&report, "kokectl debug ui's text form kept").0,
            "{report}"
        );
        assert!(line(&report, "the frames stop when still").0, "{report}");
    }

    /// The watches as this tree's helper and client record them (CP-M6-R R4-1): each its
    /// events from the bind (the toplevels' and the workspaces' and the heads' `done`, the
    /// power control's `mode`), an `ended` record of how it ended (`how`) and the client's
    /// exit code in `watch-*.exit`; `ends` gives each watch's end as (how, exit), in the order
    /// of [`super::WATCHES`].
    fn bound_watches(ends: Option<[(&str, &str); 4]>) -> Vec<(String, String)> {
        let events = [
            "{\"t\":1000,\"event\":\"toplevel\",\"handle\":1}\n\
             {\"t\":1000,\"event\":\"done\",\"handle\":1}\n",
            "{\"t\":1000,\"event\":\"group\",\"group\":1}\n{\"t\":1000,\"event\":\"done\"}\n",
            "{\"t\":1000,\"event\":\"head\",\"head\":1}\n\
             {\"t\":1000,\"event\":\"done\",\"serial\":1}\n",
            "{\"t\":1000,\"output\":\"DP-4\",\"event\":\"mode\",\"mode\":\"on\"}\n",
        ];
        let mut records = Vec::new();
        for (n, watch) in super::WATCHES.iter().enumerate() {
            let mut text = format!("{{\"build\":\"{BUILD}\"}}\n{}", events[n]);
            if let Some(ends) = ends {
                let (how, exit) = ends[n];
                if !how.is_empty() {
                    text += &format!("{{\"t\":99000,\"event\":\"ended\",\"how\":\"{how}\"}}\n");
                }
                if !exit.is_empty() {
                    records.push((watch.replace(".jsonl", ".exit"), format!("{exit}\n")));
                }
            }
            records.push(((*watch).to_owned(), text));
        }
        records.sort();
        records
    }

    fn records_report(files: &RunFiles) -> Report {
        let mut report = empty_report("records");
        report.check_s11_records(files);
        report
    }

    /// CP-M6-R R4-1: a watch passes on its events from the bind and a clean end, not on its
    /// build line alone. A record of the build line alone, a bind that failed (exit 1 after an
    /// `error` end), a watch killed without its end, or one whose client exited otherwise
    /// fails; the end kokeWM's exit tells (`term`), the time up and the input's end pass.
    #[test]
    fn a_watch_needs_its_events_and_a_clean_end() {
        let clean = [("term", "0"), ("term", "0"), ("time", "0"), ("done", "0")];
        let files = run("s11-check", "", bound_watches(Some(clean)), "");
        let report = records_report(&files);
        assert!(report.passed(), "{report}");

        // The build line alone: no bind's events.
        let files = run("s11-check", "", watches(&[]), "");
        let report = records_report(&files);
        assert!(!report.passed(), "{report}");
        let (passed, text) = line(&report, "the test client's watch-toplevels.jsonl bound");
        assert!(!passed && text.contains("no done"), "{text}");
        let (passed, text) = line(&report, "the test client's watch-power.jsonl bound");
        assert!(!passed && text.contains("no mode"), "{text}");

        // A bind that failed: the build line, an error's end, exit 1.
        let mut records = bound_watches(Some(clean));
        for (name, text) in &mut records {
            if name == "watch-workspaces.jsonl" {
                *text = format!(
                    "{{\"build\":\"{BUILD}\"}}\n{{\"t\":900,\"event\":\"ended\",\"how\":\"error\"}}\n"
                );
            } else if name == "watch-workspaces.exit" {
                *text = "1\n".to_owned();
            }
        }
        let report = records_report(&run("s11-check", "", records, ""));
        let (passed, text) = line(&report, "the test client's watch-workspaces.jsonl bound");
        assert!(!passed && text.contains("no done"), "{text}");
        let (passed, text) = line(&report, "the test client's watch-workspaces.jsonl ended");
        assert!(
            !passed && text.contains("error") && text.contains("exit 1"),
            "{text}"
        );

        // Killed without its end (no ended record; the shell's 143), and an exit not 0.
        for (ends, watch, why) in [
            (
                [("term", "0"), ("", "143"), ("term", "0"), ("term", "0")],
                "watch-workspaces.jsonl",
                "no ended record",
            ),
            (
                [("term", "0"), ("term", "0"), ("term", "1"), ("term", "0")],
                "watch-outputs.jsonl",
                "exit 1",
            ),
            (
                [("term", "0"), ("term", "0"), ("term", "0"), ("term", "")],
                "watch-power.jsonl",
                "no exit code",
            ),
        ] {
            let report = records_report(&run("s11-check", "", bound_watches(Some(ends)), ""));
            let (passed, text) = line(&report, &format!("the test client's {watch} ended"));
            assert!(!passed && text.contains(why), "{why}: {text}");
        }

        // The power control's `failed` (DP-4 unplugged; J-5035) is an end in the runs whose
        // steps pull DP-4's cable alone: s11-edges and s11-outputs.
        let failed = [("term", "0"), ("term", "0"), ("term", "0"), ("failed", "2")];
        for unplugging in ["s11-edges", "s11-outputs"] {
            let report = records_report(&run(unplugging, "", bound_watches(Some(failed)), ""));
            assert!(report.passed(), "{unplugging}: {report}");
        }
        let report = records_report(&run("s11-check", "", bound_watches(Some(failed)), ""));
        let (passed, text) = line(&report, "the test client's watch-power.jsonl ended");
        assert!(!passed && text.contains("failed"), "{text}");
    }

    /// A recording of the frozen acceptance tree (d9b18c3d: no `ended` record, no
    /// `watch-*.exit`) is still judged: the bind's events are checked, the ends are noted as
    /// not checkable, not failed.
    #[test]
    fn a_recording_without_the_ends_is_judged_on_what_it_has() {
        let files = run("s11-check", "", bound_watches(None), "");
        let report = records_report(&files);
        assert!(report.passed(), "{report}");
        let all = report.to_string();
        assert!(
            all.contains("not checked: a recording without the watches' ends"),
            "{all}"
        );
        let files = run("s11-check", "", watches(&[]), "");
        assert!(!records_report(&files).passed());
    }

    /// A helper copy of this tree (`sh s11.sh watch` keeps each watch's exit code).
    const KEEPS: &str = "    watched() {\n      (\n        trap : TERM\n        \"$client\" \"$@\" \
                         >\"$dir/watch-$name.jsonl\"\n        echo \"$?\" \
                         >\"$dir/watch-$name.exit\"\n      ) &\n    }\n";
    /// A helper copy of the frozen acceptance tree (d9b18c3d: the watches without their codes).
    const FROZEN: &str = "    \"$client\" foreign-toplevel watch --for \"$limit\" \
                          >\"$dir/watch-toplevels.jsonl\" 2>\"$dir/watch-toplevels.err\" &\n";

    /// The run's own helper (its copy `s11.sh` in the run's directory) tells a recording of
    /// this tree from one of the frozen acceptance tree (d9b18c3d), not the ends' absence: a
    /// helper that keeps each watch's exit code (`watch-$name.exit`) with no end recorded at
    /// all (the clients and their shells KILLed, a client that hung on SIGTERM) fails; the
    /// frozen helper's recording is still noted.
    #[test]
    fn a_recording_of_a_helper_that_keeps_the_ends_needs_them() {
        let with_helper = |helper: &str| {
            let mut files = run("s11-check", "", bound_watches(None), "");
            files.s11.helper = Some(helper.to_owned());
            files
        };
        let report = records_report(&with_helper(KEEPS));
        assert!(!report.passed(), "{report}");
        let (passed, text) = line(&report, "the watches' ends");
        assert!(!passed && text.contains("none recorded"), "{report}");
        let report = records_report(&with_helper(FROZEN));
        assert!(report.passed(), "{report}");
        assert!(report.to_string().contains("ends not checked"), "{report}");
    }

    /// The subscriber of a run whose helper keeps the ends (this tree's: its client writes the
    /// subscriber's `ended` record) needs that record; the frozen tree's is noted.
    #[test]
    fn a_subscriber_of_a_helper_that_keeps_the_ends_needs_its_end() {
        let subscriber = "{\"t\":1,\"event\":\"reading\"}\n\
             {\"t\":2,\"seq\":1,\"event\":\"sync\",\"bytes\":100}\n\
             {\"t\":2,\"seq\":4,\"lagged\":2,\"bytes\":20}\n\
             {\"t\":2,\"seq\":5,\"event\":\"sync\",\"bytes\":100}\n";
        let events = "{\"seq\":1,\"event\":\"sync\"}\n{\"seq\":2,\"event\":\"focus\"}\n";
        let churn =
            "{\"t\":1,\"mapped\":0,\"unmapped\":0}\n{\"t\":9,\"mapped\":4000,\"unmapped\":4000}\n";
        let events_run = |helper: Option<&str>| {
            let mut files = run(
                "s11-events",
                "",
                watches(&[
                    ("subscriber.jsonl", subscriber),
                    ("events.jsonl", events),
                    ("churn.jsonl", churn),
                ]),
                "",
            );
            files.s11.helper = helper.map(str::to_owned);
            row(&files, S11Row::Events)
        };
        const ENDED: &str = "the subscriber's stream was not closed by kokeWM";
        let (passed, text) = line(&events_run(Some(KEEPS)), ENDED);
        assert!(
            !passed && text.contains("no ended record (the run's helper and client record it)"),
            "{text}"
        );
        // A note, not a check.
        let (_, text) = line(&events_run(Some(FROZEN)), ENDED);
        assert!(text.contains("not checked"), "{text}");
    }

    /// s11-hygiene opens no window: its toplevel watch has no `done` to tell its bind, which is
    /// not asked there (its end is).
    #[test]
    fn a_run_without_a_window_asks_no_toplevel_done() {
        let clean = [("term", "0"), ("term", "0"), ("term", "0"), ("term", "0")];
        let mut records = bound_watches(Some(clean));
        for (name, text) in &mut records {
            if name == "watch-toplevels.jsonl" {
                *text = format!(
                    "{{\"build\":\"{BUILD}\"}}\n{{\"t\":99000,\"event\":\"ended\",\"how\":\"term\"}}\n"
                );
            }
        }
        let report = records_report(&run("s11-hygiene", "", records.clone(), ""));
        assert!(report.passed(), "{report}");
        let report = records_report(&run("s11-check", "", records, ""));
        assert!(!report.passed(), "{report}");
    }

    /// CP-M6-R R4-1 (3): in s11-edges a watch (but the power control's, J-5035) must end after
    /// the last loss was rebuilt; one that ended before it fails, even cleanly.
    #[test]
    fn s11_edges_needs_the_watches_bound_past_the_last_loss() {
        let recovered = |s: u32| {
            at(
                s,
                &format!("INFO kokewm_core::app::recovery: gpu recovered n={s} outcome=idle"),
            )
        };
        let log = recovered(10) + &recovered(20) + &recovered(30);
        let failed = [("term", "0"), ("term", "0"), ("term", "0"), ("failed", "2")];
        let start = "the watches stayed bound to the end";
        let report = row(
            &run("s11-edges", &log, bound_watches(Some(failed)), ""),
            S11Row::Edges,
        );
        let (passed, text) = line(&report, start);
        assert!(passed, "{text}");
        let mut records = bound_watches(Some(failed));
        for (name, text) in &mut records {
            if name == "watch-outputs.jsonl" {
                // Ended at 25 s of the run (CLOCK_MONOTONIC 26 s), before the third loss.
                *text = text.replace(
                    "\"t\":99000,\"event\":\"ended\"",
                    "\"t\":26000,\"event\":\"ended\"",
                );
            }
        }
        let report = row(&run("s11-edges", &log, records, ""), S11Row::Edges);
        let (passed, text) = line(&report, start);
        assert!(!passed && text.contains("watch-outputs.jsonl"), "{text}");
        let report = row(
            &run("s11-edges", &log, bound_watches(None), ""),
            S11Row::Edges,
        );
        let (passed, text) = line(&report, start);
        assert!(passed && text.contains("not checked"), "{text}");
    }

    /// S11 passes on one build only with every required row passed on it; s11-panel is a
    /// record and not required.
    #[test]
    fn s11_passes_only_with_every_required_row_on_its_last_build() {
        let rows: Vec<(&str, Option<&str>, bool)> = super::S11_ROWS
            .iter()
            .map(|&r| (r, Some(BUILD), true))
            .collect();
        let (text, passed) = session_summary(&rows);
        assert!(passed, "{text}");
        assert!(
            text.ends_with(&format!("S11: PASS on build {BUILD}\n")),
            "{text}"
        );
        assert!(!text.contains("s11-panel"), "{text}");
        let mut rows = rows;
        rows.push(("s11-check", Some("another-build-of-r"), true));
        let (text, passed) = session_summary(&rows);
        assert!(!passed && text.contains("s11-glass"), "{text}");
    }
}
