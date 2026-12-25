// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-frame statistics as logfmt lines (`--stats FILE`). Times are CLOCK_MONOTONIC in
//! nanoseconds; absent values are left out of the line.
//!
//! One line per present attempt that ends in a commit, a skip or an exhausted swapchain,
//! and per commit without a buffer. An attempt that fails and is retried (a render or
//! allocation error) has no line: the retry's line follows, or the session ends with exit
//! code 4.
//!
//! A commit's line waits for the event that ends its frame: the host's frame done (nested),
//! or the vblank of its flip (TTY). A line without `t_frame_done` is one whose event never
//! came (before the exit, say).
//!
//! The TTY's heads write to one file, each through its own writer, whose lines begin with
//! the head's connector (`output=DP-2`); each head's lines count their own `seq`.
//!
//! A TTY frame's flip tells the VRR of its head then ([`VrrLine`], m5a-s9 3.3: `vrr=` the value
//! wanted, the one the next commit writes, the one the pending flip wrote, and the one the
//! screen runs at, each `on` or `off`).
//!
//! A frame whose start was planned (m5a-plan 4.7) tells its plan ([`StartRecord`]): its
//! target, the class and estimate of its cost, why it started at once or how much later it
//! started, and its refresh; `tty_report` splits the missed vblanks by them (m5a-plan 3 の
//! 20, T3). It tells when the earliest client commit it shows first was applied and the
//! earliest input before it (`t_client_commit=`, `t_input=`: the scheduler's A/B measures
//! from them, ADR-006's M5a addendum S2), and a TTY frame what its planes took
//! ([`PlaneLine`], m5a-s9 3.3). A submitted frame tells when kokeWM first saw the GPU complete
//! its work (`t_gpu_done=`, J-2201): its GPU time from `t_commit`, the wait in the queue
//! included, as the estimate counts it.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Write as _};
use std::path::Path;
use std::time::Duration;

use koke_render::FrameTimes;
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;
use koke_timing::{CostClass, Grid, NowReason, Planned, Start};

use super::redraw::ClientCommit;
use crate::output::FrameId;
use crate::output::drm::InFence;

/// How a frame ended, as logged.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum StatsOutcome {
    Submitted,
    Skipped,
    Exhausted,
    Bufferless,
}

impl StatsOutcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::Skipped => "skipped",
            Self::Exhausted => "exhausted",
            Self::Bufferless => "bufferless",
        }
    }
}

/// One frame line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameStats {
    pub(crate) seq: u64,
    pub(crate) t_render: MonoTime,
    pub(crate) t_commit: Option<MonoTime>,
    pub(crate) t_frame_done: Option<MonoTime>,
    /// When the CPU first saw the GPU complete the frame's work (J-2201): from `t_commit`,
    /// the GPU's time with its submission's wait in the queue.
    pub(crate) t_gpu_done: Option<MonoTime>,
    /// TTY: when the first damage of the frame was recorded (a commit applied, or a change
    /// of the windows), not when the loop took it after the dispatch, after the frame before
    /// began (m3-plan 3 の 52).
    pub(crate) t_damage: Option<MonoTime>,
    pub(crate) outcome: StatsOutcome,
    /// Not reported yet by the output (M1a): left out of the line.
    pub(crate) damage_px: Option<u64>,
    /// Not reported yet by the output (M1a): left out of the line.
    pub(crate) age: Option<u8>,
    pub(crate) slot: Option<u8>,
    pub(crate) modifier: Option<u64>,
    pub(crate) ack: Option<u32>,
    /// Whether the frame done found work: damage to draw, or clients waiting for a frame
    /// callback (which the frame done answers, and whose drawing follows).
    pub(crate) work_at_done: Option<bool>,
    /// Submitted frames the GPU had not completed, this one included.
    pub(crate) in_flight: Option<u32>,
    /// Nested: the number of the host commit the frame made, the `commit=N` of the host's
    /// frame done log lines (`seq` also counts the attempts that commit nothing).
    pub(crate) host_commit: Option<u64>,
    /// TTY: the CRTC's vblank sequence number at the flip.
    pub(crate) vblank_seq: Option<u32>,
    /// TTY: what the flip's IN_FENCE_FD was.
    pub(crate) in_fence: Option<InFence>,
    /// TTY: the commit re-applied the whole state (written only when true).
    pub(crate) modeset: bool,
    /// TTY: whether the GPU had completed the frame when its flip was reported (left out
    /// if the GPU could not be asked).
    pub(crate) gpu_done: Option<bool>,
    /// The frame queued for display, by its presenter's id (m5a-plan 4.10).
    pub(crate) frame: Option<FrameId>,
    /// The frame's point, to read its GPU times by (not written); none for a frame without
    /// GPU work.
    pub(crate) point: Option<GpuPoint>,
    /// The GPU time of the frame's passes (m3-plan Z3), once read.
    pub(crate) gpu: Option<FrameTimes>,
    /// The plan of the frame's start, if it was planned.
    pub(crate) start: Option<StartRecord>,
    /// When the earliest client commit the frame shows first was applied (ADR-006's M5a
    /// addendum S2, 1).
    pub(crate) t_client_commit: Option<MonoTime>,
    /// When the earliest input the frame shows first came (the input before its earliest
    /// client commit).
    pub(crate) t_input: Option<MonoTime>,
    /// The longest a commit the frame shows first was held for its client's fence, in the
    /// loop and so not in kokeWM's GPU time (m5b-plan E3; `app::implicit_sync`).
    pub(crate) client_fence_wait: Option<Duration>,
    /// TTY: what its planes took.
    pub(crate) planes: Option<PlaneLine>,
    /// TTY: its head's VRR at its flip.
    pub(crate) vrr: Option<VrrLine>,
    pub(crate) wakeups: u64,
}

/// A head's VRR as a frame's line tells it (`vrr=D/P/Q/A`, m5a-tables 4.4's four stages): the
/// value wanted, the one the next commit writes, the one the pending flip wrote (`off`
/// without one), and the one the screen runs at (`off` before the first flip).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VrrLine {
    pub(crate) desired: bool,
    pub(crate) prepared: bool,
    pub(crate) queued: bool,
    pub(crate) applied: bool,
}

impl VrrLine {
    fn value(self) -> String {
        let on = |v: bool| if v { "on" } else { "off" };
        format!(
            "{}/{}/{}/{}",
            on(self.desired),
            on(self.prepared),
            on(self.queued),
            on(self.applied)
        )
    }
}

/// What a TTY frame's planes took, as its line tells it (m5a-s9 3.3): `primary=composited|
/// scanout`, `overlays=<taken>/<wanted>` (the client buffers on overlay planes, and the
/// overlay candidates the frame offered them), and `cursor=plane|composited:<reason>|
/// not-taken:<point>|hidden`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlaneLine {
    pub(crate) primary_scanout: bool,
    pub(crate) overlays: (u32, u32),
    pub(crate) cursor: CursorLine,
}

/// Where a frame's cursor showed, as its line tells it; the reasons and points are the plane
/// policy's names (m5a-tables 2.1 and 2.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorLine {
    /// A plane shows it.
    Plane,
    /// Composited, for this reason.
    Composited(&'static str),
    /// The plane was wanted, and not taken at this point.
    NotTaken(&'static str),
    /// No cursor shows.
    Hidden,
}

/// As the line's `cursor=` tells it: `plane`, `composited:REASON`, `not-taken:POINT`,
/// `hidden`.
impl std::fmt::Display for CursorLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plane => f.write_str("plane"),
            Self::Composited(why) => write!(f, "composited:{why}"),
            Self::NotTaken(at) => write!(f, "not-taken:{at}"),
            Self::Hidden => f.write_str("hidden"),
        }
    }
}

impl PlaneLine {
    fn fields(self) -> String {
        format!(
            "primary={} overlays={}/{} cursor={}",
            if self.primary_scanout {
                "scanout"
            } else {
                "composited"
            },
            self.overlays.0,
            self.overlays.1,
            self.cursor
        )
    }
}

/// The plan of a frame's start (m5a-plan 4.7), as its line tells it: `target=`, `class=`,
/// `estimate=` (left out without one), `start_reason=` (`planned`, or why it started at
/// once), `start_offset=` (how much later than the decision a planned start was),
/// `overload=1`, and `refresh=fixed|variable` with `interval=` (the refresh, or VRR's shortest
/// interval).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartRecord {
    /// The plan.
    pub(crate) planned: Planned,
    /// When the plan was made.
    pub(crate) decided: MonoTime,
    /// The class of the frame's cost.
    pub(crate) class: CostClass,
    /// The estimate the plan used, if there was one.
    pub(crate) estimate: Option<Duration>,
    /// When the output's frames are seen.
    pub(crate) grid: Grid,
}

impl StartRecord {
    /// The record's `key=value` fields, in the line's order.
    fn fields(&self) -> Vec<(&'static str, String)> {
        let nanos = |d: Duration| d.as_nanos().to_string();
        let mut fields = vec![
            (
                "target",
                self.planned.target.since_origin().as_nanos().to_string(),
            ),
            ("class", class_name(self.class).to_owned()),
        ];
        if let Some(estimate) = self.estimate {
            fields.push(("estimate", nanos(estimate)));
        }
        match self.planned.start {
            Start::At(t) => {
                fields.push(("start_reason", "planned".to_owned()));
                fields.push((
                    "start_offset",
                    nanos(t.saturating_duration_since(self.decided)),
                ));
            }
            Start::Now(reason) => fields.push(("start_reason", reason_name(reason).to_owned())),
        }
        if self.planned.overload {
            fields.push(("overload", "1".to_owned()));
        }
        let (refresh, interval) = match self.grid {
            Grid::Fixed { refresh, .. } => ("fixed", refresh),
            Grid::Variable { shortest, .. } => ("variable", shortest),
        };
        fields.push(("refresh", refresh.to_owned()));
        fields.push(("interval", nanos(interval)));
        fields
    }
}

/// How a cost class is logged.
pub(crate) fn class_name(class: CostClass) -> &'static str {
    match class {
        CostClass::Composite => "composite",
        CostClass::CursorOnly => "cursor-only",
        CostClass::Scanout => "scanout",
    }
}

/// How a reason to start at once is logged.
pub(crate) fn reason_name(reason: NowReason) -> &'static str {
    match reason {
        NowReason::Disabled => "disabled",
        NowReason::Vrr => "vrr",
        NowReason::Untrusted => "untrusted",
        NowReason::Cold => "cold",
        NowReason::AfterMiss => "after-miss",
        NowReason::NewPathKind => "new-path-kind",
        NowReason::NoHeadroom => "no-headroom",
        NowReason::NotLater => "not-later",
        NowReason::Sparse => "sparse",
    }
}

/// Writes frame lines to the stats file.
#[derive(Debug)]
pub(crate) struct StatsWriter {
    file: File,
    /// The output its lines are of, if it is one output's of several.
    output: Option<String>,
}

impl StatsWriter {
    /// Creates (truncates) the stats file at `path`.
    pub(crate) fn create(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: File::create(path)?,
            output: None,
        })
    }

    /// A writer to `file` (testkit's sample of the lines: `testkit::stats_sample`).
    #[cfg(feature = "testkit")]
    pub(crate) fn from_file(file: File) -> Self {
        Self { file, output: None }
    }

    /// A writer of the same file whose lines are output `name`'s (they begin with
    /// `output=NAME`). The writers share the file's offset: their lines follow each other.
    pub(crate) fn for_output(&self, name: &str) -> io::Result<Self> {
        Ok(Self {
            file: self.file.try_clone()?,
            output: Some(name.to_owned()),
        })
    }

    /// Writes one frame line.
    pub(crate) fn write(&mut self, f: &FrameStats) -> io::Result<()> {
        let nanos = |t: MonoTime| t.since_origin().as_nanos();
        let mut line = match &self.output {
            Some(name) => format!("output={name} "),
            None => String::new(),
        };
        write!(line, "seq={} t_render={}", f.seq, nanos(f.t_render))
            .expect("writing to a String cannot fail");
        let optional = [
            ("t_commit", f.t_commit.map(|t| nanos(t).to_string())),
            ("t_frame_done", f.t_frame_done.map(|t| nanos(t).to_string())),
            ("t_gpu_done", f.t_gpu_done.map(|t| nanos(t).to_string())),
            ("t_damage", f.t_damage.map(|t| nanos(t).to_string())),
            (
                "t_client_commit",
                f.t_client_commit.map(|t| nanos(t).to_string()),
            ),
            ("t_input", f.t_input.map(|t| nanos(t).to_string())),
            (
                "client_fence_wait",
                f.client_fence_wait.map(|d| d.as_nanos().to_string()),
            ),
            ("outcome", Some(f.outcome.as_str().to_owned())),
            ("frame", f.frame.map(|id| id.0.to_string())),
            ("damage_px", f.damage_px.map(|d| d.to_string())),
            ("age", f.age.map(|a| a.to_string())),
            ("slot", f.slot.map(|s| s.to_string())),
            ("modifier", f.modifier.map(|m| format!("{m:#x}"))),
            ("ack", f.ack.map(|a| a.to_string())),
            (
                "work_at_done",
                f.work_at_done.map(|w| u8::from(w).to_string()),
            ),
            ("in_flight", f.in_flight.map(|n| n.to_string())),
            ("host_commit", f.host_commit.map(|n| n.to_string())),
            ("vblank_seq", f.vblank_seq.map(|n| n.to_string())),
            ("in_fence", f.in_fence.map(|i| in_fence_name(i).to_owned())),
            ("modeset", f.modeset.then(|| "1".to_owned())),
            ("gpu_done", f.gpu_done.map(|d| u8::from(d).to_string())),
        ];
        for (key, value) in optional {
            if let Some(value) = value {
                write!(line, " {key}={value}").expect("writing to a String cannot fail");
            }
        }
        for (key, value) in f.start.iter().flat_map(StartRecord::fields) {
            write!(line, " {key}={value}").expect("writing to a String cannot fail");
        }
        if let Some(planes) = f.planes {
            write!(line, " {}", planes.fields()).expect("writing to a String cannot fail");
        }
        if let Some(vrr) = f.vrr {
            write!(line, " vrr={}", vrr.value()).expect("writing to a String cannot fail");
        }
        if let Some(gpu) = f.gpu {
            write_gpu_times(&mut line, gpu);
        }
        write!(line, " wakeups={}", f.wakeups).expect("writing to a String cannot fail");
        line.push('\n');
        self.file.write_all(line.as_bytes())
    }
}

/// The GPU time of each pass in nanoseconds (`gpu_upload= gpu_scene= gpu_backdrop=
/// gpu_encode=`, and `gpu_capture=` for the captures the frame carried; m3-plan Z3 and C2;
/// and M4's offscreen passes and M5b's tone-mapped captures, each only when the submission
/// recorded it: `gpu_snapshot= gpu_layer= gpu_mip_gen= gpu_post= gpu_tone_map=`; m5a-plan
/// T1, m5b-plan E3), then the color paths its draws took if any (`gpu_color=`, of `decode`,
/// `yuv` and `adapt` joined by `+`; m5b-plan E3), or `gpu=unknown` or `gpu=pending`.
fn write_gpu_times(line: &mut String, gpu: FrameTimes) {
    let passes = match gpu {
        FrameTimes::Pending => return line.push_str(" gpu=pending"),
        FrameTimes::Unknown => return line.push_str(" gpu=unknown"),
        FrameTimes::Measured(passes) => passes,
    };
    let fields = [
        ("gpu_upload", passes.upload),
        ("gpu_scene", passes.scene),
        ("gpu_backdrop", passes.backdrop),
        ("gpu_encode", passes.encode),
        ("gpu_capture", passes.capture),
    ];
    let offscreen = [
        ("gpu_snapshot", passes.snapshot),
        ("gpu_layer", passes.layer),
        ("gpu_mip_gen", passes.mip_gen),
        ("gpu_post", passes.post),
        ("gpu_tone_map", passes.tone_map),
    ];
    let recorded = offscreen
        .into_iter()
        .filter_map(|(key, time)| Some((key, time?)));
    for (key, time) in fields.into_iter().chain(recorded) {
        write!(line, " {key}={}", time.as_nanos()).expect("writing to a String cannot fail");
    }
    let color = passes.color;
    let paths: Vec<&str> = [
        (color.decode, "decode"),
        (color.yuv, "yuv"),
        (color.adapt, "adapt"),
    ]
    .into_iter()
    .filter_map(|(took, name)| took.then_some(name))
    .collect();
    if !paths.is_empty() {
        write!(line, " gpu_color={}", paths.join("+")).expect("writing to a String cannot fail");
    }
}

/// How an IN_FENCE_FD is logged.
fn in_fence_name(in_fence: InFence) -> &'static str {
    match in_fence {
        InFence::Pending => "pending",
        InFence::Signaled => "signaled",
        InFence::Implicit => "implicit",
    }
}

/// The frame lines of one output. The line of a commit (with or without a buffer) waits
/// for the event that ends its frame (the host's frame done, or the flip's vblank), whose
/// time it carries with whether there was work then; the next frame writes it without one
/// if the event never came.
#[derive(Debug)]
pub(crate) struct FrameLog {
    writer: StatsWriter,
    seq: u64,
    wakeups: u64,
    awaiting_done: Option<FrameStats>,
    /// The plan of the next attempt's start.
    planned: Option<StartRecord>,
    /// The earliest client commit and input the next attempt shows first, and the longest a
    /// commit it shows first was held for its fence.
    client_commit: Option<MonoTime>,
    input: Option<MonoTime>,
    fence_wait: Option<Duration>,
}

/// One present attempt, as the output reports it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameReport {
    pub(crate) outcome: StatsOutcome,
    pub(crate) t_render: MonoTime,
    /// When the commit went to the host, if one did.
    pub(crate) t_commit: Option<MonoTime>,
    pub(crate) ack: Option<u32>,
    /// For a submitted frame: the frames in flight ([`FramesInFlight::submitted`]).
    pub(crate) in_flight: Option<u32>,
    /// TTY: what the flip's IN_FENCE_FD was.
    pub(crate) in_fence: Option<InFence>,
    /// TTY: the commit re-applied the whole state.
    pub(crate) modeset: bool,
    /// For a queued frame: its id.
    pub(crate) frame: Option<FrameId>,
    /// For a frame the GPU drew: its point, to read its GPU times by.
    pub(crate) point: Option<GpuPoint>,
    /// TTY: when the frame's first damage was recorded ([`FrameStats::t_damage`]).
    pub(crate) t_damage: Option<MonoTime>,
}

impl FrameLog {
    /// A log writing to `writer`.
    pub(crate) fn new(writer: StatsWriter) -> Self {
        Self {
            writer,
            seq: 0,
            wakeups: 0,
            awaiting_done: None,
            planned: None,
            client_commit: None,
            input: None,
            fence_wait: None,
        }
    }

    /// The next present attempt's start was planned so: its line tells the plan. A later
    /// plan replaces it.
    pub(crate) fn planned(&mut self, record: StartRecord) {
        self.planned = Some(record);
    }

    /// The next present attempt shows `commit` first (`t_client_commit=`, `t_input=`,
    /// `client_fence_wait=`): the earliest commit and input of those told before it, and the
    /// longest wait for a fence, are its line's.
    pub(crate) fn shows_first(&mut self, commit: ClientCommit) {
        let earliest = |a: Option<MonoTime>, b: Option<MonoTime>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.client_commit = earliest(self.client_commit, Some(commit.at));
        self.input = earliest(self.input, commit.input);
        self.fence_wait = self.fence_wait.max(commit.fence_wait);
    }

    /// What the planes of the frame queued last took (its line tells it).
    pub(crate) fn planes(&mut self, planes: PlaneLine) {
        if let Some(stats) = &mut self.awaiting_done {
            stats.planes = Some(planes);
        }
    }

    /// The event loop woke up.
    pub(crate) fn woke(&mut self) {
        self.wakeups += 1;
    }

    /// Records a present attempt that did not fail (see the module doc).
    pub(crate) fn frame(&mut self, report: FrameReport) {
        self.record(report, None);
    }

    /// Records a present attempt of the nested mode that did not fail, as [`Self::frame`],
    /// with the number of the host commit it made if it made one (see
    /// [`FrameStats::host_commit`]).
    pub(crate) fn nested_frame(&mut self, report: FrameReport, host_commit: Option<u64>) {
        self.record(report, host_commit);
    }

    fn record(&mut self, report: FrameReport, host_commit: Option<u64>) {
        self.flush();
        self.seq += 1;
        let stats = FrameStats {
            seq: self.seq,
            t_render: report.t_render,
            t_commit: report.t_commit,
            t_frame_done: None,
            t_gpu_done: None,
            t_damage: report.t_damage,
            outcome: report.outcome,
            damage_px: None,
            age: None,
            slot: None,
            modifier: None,
            ack: report.ack,
            work_at_done: None,
            in_flight: report.in_flight,
            host_commit,
            vblank_seq: None,
            in_fence: report.in_fence,
            modeset: report.modeset,
            gpu_done: None,
            frame: report.frame,
            point: report.point,
            gpu: None,
            start: self.planned.take(),
            t_client_commit: self.client_commit.take(),
            t_input: self.input.take(),
            client_fence_wait: self.fence_wait.take(),
            planes: None,
            vrr: None,
            wakeups: std::mem::take(&mut self.wakeups),
        };
        if report.t_commit.is_some() {
            self.awaiting_done = Some(stats);
        } else {
            self.write(&stats);
        }
    }

    /// Reads the GPU times of the line waiting for its frame done or vblank with `read`
    /// (which never blocks), before that event writes it.
    pub(crate) fn gpu_times(&mut self, read: impl Fn(GpuPoint) -> FrameTimes) {
        if let Some(stats) = &mut self.awaiting_done
            && let Some(point) = stats.point
        {
            stats.gpu = Some(read(point));
        }
    }

    /// Reads when the CPU saw the GPU complete the line waiting for its frame done or vblank
    /// with `read`, before that event writes it.
    pub(crate) fn gpu_done_seen(&mut self, read: impl Fn(GpuPoint) -> Option<MonoTime>) {
        if let Some(stats) = &mut self.awaiting_done
            && let Some(point) = stats.point
        {
            stats.t_gpu_done = read(point);
        }
    }

    /// The host's frame done arrived at `t`, finding work for a frame or not.
    pub(crate) fn frame_done(&mut self, t: MonoTime, work: bool) {
        if let Some(mut stats) = self.awaiting_done.take() {
            stats.t_frame_done = Some(t);
            stats.work_at_done = Some(work);
            self.write(&stats);
        }
    }

    /// The head's VRR as the flip of the line waiting for it left it (its line tells it).
    pub(crate) fn vrr_at_flip(&mut self, vrr: VrrLine) {
        if let Some(stats) = &mut self.awaiting_done {
            stats.vrr = Some(vrr);
        }
    }

    /// The flip of the queued frame happened at the vblank `seq` at `t`, finding work for a
    /// frame or not, and with the GPU done with the frame or not (`None`: unknown).
    pub(crate) fn vblank(
        &mut self,
        t: MonoTime,
        seq: Option<u32>,
        work: bool,
        gpu_done: Option<bool>,
    ) {
        if let Some(mut stats) = self.awaiting_done.take() {
            stats.t_frame_done = Some(t);
            stats.work_at_done = Some(work);
            stats.vblank_seq = seq;
            stats.gpu_done = gpu_done;
            self.write(&stats);
        }
    }

    /// Writes the line still waiting for its frame done or vblank.
    pub(crate) fn flush(&mut self) {
        if let Some(stats) = self.awaiting_done.take() {
            self.write(&stats);
        }
    }

    fn write(&mut self, stats: &FrameStats) {
        if let Err(e) = self.writer.write(stats) {
            tracing::warn!(%e, "cannot write frame statistics");
        }
    }
}

/// The submitted frames whose GPU work may still run.
#[derive(Debug, Default)]
pub(crate) struct FramesInFlight {
    points: VecDeque<GpuPoint>,
}

impl FramesInFlight {
    /// Records a frame submitted as `point` when the GPU had completed `completed`, and
    /// returns how many frames are in flight, this one included.
    pub(crate) fn submitted(&mut self, point: GpuPoint, completed: GpuPoint) -> u32 {
        self.points.retain(|&p| p > completed);
        self.points.push_back(point);
        u32::try_from(self.points.len()).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_resource::retire::GpuPoint;
    use koke_time::MonoTime;

    use koke_timing::CostClass;

    use super::{
        FrameLog, FrameReport, FrameStats, FramesInFlight, StartRecord, StatsOutcome, StatsWriter,
        VrrLine,
    };
    use crate::output::FrameId;
    use crate::output::drm::InFence;

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    #[test]
    fn outcomes_are_logged_by_name() {
        let names = [
            StatsOutcome::Submitted,
            StatsOutcome::Skipped,
            StatsOutcome::Exhausted,
            StatsOutcome::Bufferless,
        ]
        .map(StatsOutcome::as_str);
        assert_eq!(names, ["submitted", "skipped", "exhausted", "bufferless"]);
    }

    #[test]
    fn frames_are_written_as_logfmt_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        std::fs::write(&path, "stale\n").unwrap();
        let mut writer = StatsWriter::create(&path).unwrap();
        writer
            .write(&FrameStats {
                seq: 1,
                t_render: at(1000),
                t_commit: Some(at(1002)),
                t_frame_done: Some(at(1016)),
                t_gpu_done: None,
                t_damage: None,
                outcome: StatsOutcome::Submitted,
                damage_px: Some(4096),
                age: Some(2),
                slot: Some(1),
                modifier: Some(0x0100_0000_0000_0009),
                ack: Some(7),
                work_at_done: Some(true),
                in_flight: Some(2),
                host_commit: None,
                vblank_seq: None,
                in_fence: None,
                modeset: false,
                gpu_done: None,
                frame: None,
                point: None,
                gpu: None,
                start: None,
                t_client_commit: None,
                t_input: None,
                client_fence_wait: None,
                planes: None,
                vrr: None,
                wakeups: 3,
            })
            .unwrap();
        writer
            .write(&FrameStats {
                seq: 2,
                t_render: at(1017),
                t_commit: None,
                t_frame_done: None,
                t_gpu_done: None,
                t_damage: None,
                outcome: StatsOutcome::Bufferless,
                damage_px: None,
                age: None,
                slot: None,
                modifier: None,
                ack: Some(8),
                work_at_done: None,
                in_flight: None,
                host_commit: None,
                vblank_seq: None,
                in_fence: None,
                modeset: false,
                gpu_done: None,
                frame: None,
                point: None,
                gpu: None,
                start: None,
                t_client_commit: None,
                t_input: None,
                client_fence_wait: None,
                planes: None,
                vrr: None,
                wakeups: 1,
            })
            .unwrap();
        drop(writer);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=1000000000 t_commit=1002000000 t_frame_done=1016000000 \
             outcome=submitted damage_px=4096 age=2 slot=1 modifier=0x100000000000009 ack=7 \
             work_at_done=1 in_flight=2 wakeups=3\n\
             seq=2 t_render=1017000000 outcome=bufferless ack=8 wakeups=1\n"
        );
    }

    /// The TTY's heads write one file, each line naming its head's output, each head
    /// counting its own frames.
    #[test]
    fn the_writers_of_two_outputs_share_one_file_and_name_their_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let file = StatsWriter::create(&path).unwrap();
        let mut left = FrameLog::new(file.for_output("HDMI-A-2").unwrap());
        let mut right = FrameLog::new(file.for_output("DP-2").unwrap());
        let skipped = |t| FrameReport {
            outcome: StatsOutcome::Skipped,
            t_render: at(t),
            t_commit: None,
            ack: None,
            in_flight: None,
            in_fence: None,
            modeset: false,
            frame: None,
            point: None,
            t_damage: None,
        };

        left.frame(skipped(1));
        right.frame(skipped(2));
        left.frame(skipped(3));
        left.flush();
        right.flush();

        let text = std::fs::read_to_string(&path).unwrap();
        let heads: Vec<&str> = text
            .lines()
            .map(|line| line.split(" t_render").next().unwrap())
            .collect();
        assert_eq!(
            heads,
            [
                "output=HDMI-A-2 seq=1",
                "output=DP-2 seq=1",
                "output=HDMI-A-2 seq=2"
            ]
        );
    }

    #[test]
    fn a_frame_done_line_tells_whether_work_was_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        let commit = |t: u64, in_flight: Option<u32>| FrameReport {
            outcome: StatsOutcome::Submitted,
            t_render: at(t),
            t_commit: Some(at(t)),
            ack: None,
            in_flight,
            in_fence: None,
            modeset: false,
            frame: None,
            point: None,
            t_damage: None,
        };
        log.frame(commit(10, Some(1)));
        log.frame_done(at(26), true);
        log.frame(commit(27, Some(2)));
        log.frame_done(at(43), false);
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=10000000 t_frame_done=26000000 \
             outcome=submitted work_at_done=1 in_flight=1 wakeups=0\n\
             seq=2 t_render=27000000 t_commit=27000000 t_frame_done=43000000 \
             outcome=submitted work_at_done=0 in_flight=2 wakeups=0\n"
        );
    }

    /// A nested line names the host commit its frame made after `in_flight`; an attempt that
    /// committed nothing leaves it out, so `seq` and `host_commit` part.
    #[test]
    fn a_nested_line_names_its_host_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        let report = |outcome, t: u64, committed: bool| FrameReport {
            outcome,
            t_render: at(t),
            t_commit: committed.then(|| at(t + 1)),
            ack: None,
            in_flight: (outcome == StatsOutcome::Submitted).then_some(1),
            in_fence: None,
            modeset: false,
            frame: None,
            point: None,
            t_damage: None,
        };
        log.nested_frame(report(StatsOutcome::Submitted, 10, true), Some(1));
        log.frame_done(at(26), true);
        log.nested_frame(report(StatsOutcome::Skipped, 27, false), None);
        log.nested_frame(report(StatsOutcome::Bufferless, 28, true), Some(2));
        log.frame_done(at(43), false);
        log.nested_frame(report(StatsOutcome::Submitted, 44, true), Some(3));
        log.flush();
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             outcome=submitted work_at_done=1 in_flight=1 host_commit=1 wakeups=0\n\
             seq=2 t_render=27000000 outcome=skipped wakeups=0\n\
             seq=3 t_render=28000000 t_commit=29000000 t_frame_done=43000000 \
             outcome=bufferless work_at_done=0 host_commit=2 wakeups=0\n\
             seq=4 t_render=44000000 t_commit=45000000 outcome=submitted in_flight=1 \
             host_commit=3 wakeups=0\n"
        );
    }

    #[test]
    fn frames_in_flight_are_those_the_gpu_has_not_completed() {
        let point = GpuPoint::new;
        let mut frames = FramesInFlight::default();
        assert_eq!(frames.submitted(point(3), point(2)), 1);
        assert_eq!(
            frames.submitted(point(5), point(2)),
            2,
            "3 is still running"
        );
        assert_eq!(
            frames.submitted(point(6), point(3)),
            2,
            "3 completed, 5 runs"
        );
        assert_eq!(frames.submitted(point(9), point(8)), 1);
    }

    #[test]
    fn a_commit_line_waits_for_its_frame_done() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        log.woke();
        log.frame(FrameReport {
            outcome: StatsOutcome::Submitted,
            t_render: at(10),
            t_commit: Some(at(11)),
            ack: Some(3),
            in_flight: Some(1),
            in_fence: None,
            modeset: false,
            frame: None,
            point: None,
            t_damage: None,
        });
        log.woke();
        log.woke();
        log.frame_done(at(27), false);
        log.frame(FrameReport {
            outcome: StatsOutcome::Exhausted,
            t_render: at(30),
            t_commit: None,
            ack: None,
            in_flight: None,
            in_fence: None,
            modeset: false,
            frame: None,
            point: None,
            t_damage: None,
        });
        log.frame(FrameReport {
            outcome: StatsOutcome::Bufferless,
            t_render: at(40),
            t_commit: Some(at(40)),
            ack: Some(4),
            in_flight: None,
            in_fence: None,
            modeset: false,
            frame: None,
            point: None,
            t_damage: None,
        });
        log.flush();
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=27000000 \
             outcome=submitted ack=3 work_at_done=0 in_flight=1 wakeups=1\n\
             seq=2 t_render=30000000 outcome=exhausted wakeups=2\n\
             seq=3 t_render=40000000 t_commit=40000000 outcome=bufferless ack=4 wakeups=0\n"
        );
    }

    /// A TTY line of a submitted frame, as `FrameLog` writes it after its vblank.
    fn tty_line(seq: u64) -> FrameStats {
        FrameStats {
            seq,
            t_render: at(1000),
            t_commit: Some(at(1002)),
            t_frame_done: Some(at(1016)),
            t_gpu_done: None,
            t_damage: None,
            outcome: StatsOutcome::Submitted,
            damage_px: None,
            age: None,
            slot: None,
            modifier: None,
            ack: None,
            work_at_done: Some(true),
            in_flight: Some(1),
            host_commit: None,
            vblank_seq: Some(123_456),
            in_fence: Some(InFence::Pending),
            modeset: false,
            gpu_done: Some(true),
            frame: None,
            point: None,
            gpu: None,
            start: None,
            t_client_commit: None,
            t_input: None,
            client_fence_wait: None,
            planes: None,
            vrr: None,
            wakeups: 3,
        }
    }

    /// The TTY fields follow `in_flight`; each is left out while unknown (a nested line, or
    /// a flip whose event never came), and `modeset` is written only for a modeset.
    #[test]
    fn tty_fields_are_written_only_when_known() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut writer = StatsWriter::create(&path).unwrap();
        writer.write(&tty_line(1)).unwrap();
        for (seq, in_fence) in [(2, InFence::Signaled), (3, InFence::Implicit)] {
            writer
                .write(&FrameStats {
                    in_fence: Some(in_fence),
                    gpu_done: Some(false),
                    ..tty_line(seq)
                })
                .unwrap();
        }
        writer
            .write(&FrameStats {
                t_frame_done: None,
                t_gpu_done: None,
                work_at_done: None,
                vblank_seq: None,
                gpu_done: None,
                ..tty_line(4)
            })
            .unwrap();
        drop(writer);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=1000000000 t_commit=1002000000 t_frame_done=1016000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=123456 in_fence=pending \
             gpu_done=1 wakeups=3\n\
             seq=2 t_render=1000000000 t_commit=1002000000 t_frame_done=1016000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=123456 in_fence=signaled \
             gpu_done=0 wakeups=3\n\
             seq=3 t_render=1000000000 t_commit=1002000000 t_frame_done=1016000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=123456 in_fence=implicit \
             gpu_done=0 wakeups=3\n\
             seq=4 t_render=1000000000 t_commit=1002000000 outcome=submitted in_flight=1 \
             in_fence=pending wakeups=3\n"
        );
    }

    fn tty_commit(t: u64, modeset: bool) -> FrameReport {
        FrameReport {
            outcome: StatsOutcome::Submitted,
            t_render: at(t),
            t_commit: Some(at(t + 1)),
            ack: None,
            in_flight: Some(1),
            in_fence: Some(InFence::Pending),
            modeset,
            frame: None,
            point: None,
            t_damage: None,
        }
    }

    /// A queued frame's line waits for its flip's vblank, whose time, sequence, pending work
    /// and GPU state it carries; a line whose vblank never came is written without them.
    #[test]
    fn a_tty_line_waits_for_its_vblank() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        log.frame(tty_commit(10, false));
        log.woke();
        log.vblank(at(26), Some(700), true, Some(true));
        log.frame(tty_commit(27, false));
        log.vblank(at(43), None, false, Some(false));
        log.frame(tty_commit(44, false));
        log.flush();
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=700 in_fence=pending \
             gpu_done=1 wakeups=0\n\
             seq=2 t_render=27000000 t_commit=28000000 t_frame_done=43000000 \
             outcome=submitted work_at_done=0 in_flight=1 in_fence=pending gpu_done=0 \
             wakeups=1\n\
             seq=3 t_render=44000000 t_commit=45000000 outcome=submitted in_flight=1 \
             in_fence=pending wakeups=0\n"
        );
    }

    /// m5a-s9 3.3: a flip tells its head's VRR at it (`vrr=D/P/Q/A`); a line whose flip
    /// told none leaves it out.
    #[test]
    fn a_tty_line_carries_its_heads_vrr_at_the_flip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        log.frame(tty_commit(10, false));
        log.vrr_at_flip(VrrLine {
            desired: true,
            prepared: true,
            queued: false,
            applied: true,
        });
        log.vblank(at(26), Some(700), false, Some(true));
        log.vrr_at_flip(VrrLine::default());
        log.frame(tty_commit(27, false));
        log.vblank(at(43), Some(701), false, Some(true));
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             outcome=submitted work_at_done=0 in_flight=1 vblank_seq=700 in_fence=pending \
             gpu_done=1 vrr=on/on/off/on wakeups=0\n\
             seq=2 t_render=27000000 t_commit=28000000 t_frame_done=43000000 \
             outcome=submitted work_at_done=0 in_flight=1 vblank_seq=701 in_fence=pending \
             gpu_done=1 wakeups=0\n"
        );
    }

    /// A flip whose GPU state could not be read leaves `gpu_done` out of its line.
    #[test]
    fn a_vblank_with_the_gpu_state_unknown_leaves_gpu_done_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        log.frame(tty_commit(10, false));
        log.vblank(at(26), Some(700), true, None);
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=700 in_fence=pending \
             wakeups=0\n"
        );
    }

    #[test]
    fn a_modeset_line_is_marked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        log.frame(tty_commit(10, true));
        log.vblank(at(80), Some(1), true, Some(true));
        log.frame(tty_commit(81, false));
        log.vblank(at(97), Some(2), false, Some(true));
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=80000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=1 in_fence=pending \
             modeset=1 gpu_done=1 wakeups=0\n\
             seq=2 t_render=81000000 t_commit=82000000 t_frame_done=97000000 \
             outcome=submitted work_at_done=0 in_flight=1 vblank_seq=2 in_fence=pending \
             gpu_done=1 wakeups=0\n"
        );
    }

    fn passes(upload: u64, scene: u64, backdrop: u64, encode: u64) -> koke_render::FrameTimes {
        koke_render::FrameTimes::Measured(koke_render::PassTimes {
            upload: Duration::from_nanos(upload),
            scene: Duration::from_nanos(scene),
            backdrop: Duration::from_nanos(backdrop),
            encode: Duration::from_nanos(encode),
            capture: Duration::ZERO,
            ..koke_render::PassTimes::default()
        })
    }

    /// Z3: a submitted frame's line carries its first damage's time and the GPU time of each
    /// pass, read by the frame's point before its vblank writes the line; a frame whose
    /// times are unknown (a device that writes no timestamps) or still pending says so.
    #[test]
    fn a_tty_line_carries_its_damage_and_its_gpu_pass_times() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        let read = |point: GpuPoint| match point.get() {
            9 => passes(1000, 250_000, 30_000, 120_000),
            10 => koke_render::FrameTimes::Unknown,
            _ => koke_render::FrameTimes::Pending,
        };
        for (n, t) in [(9, 10), (10, 27), (11, 44)] {
            log.frame(FrameReport {
                frame: None,
                point: Some(GpuPoint::new(n)),
                t_damage: Some(at(t - 3)),
                ..tty_commit(t, false)
            });
            log.gpu_times(read);
            log.vblank(at(t + 16), Some(700 + n as u32), true, Some(true));
        }
        // A line without a point (a skipped frame) asks nothing.
        log.frame(FrameReport {
            outcome: StatsOutcome::Skipped,
            t_commit: None,
            in_flight: None,
            in_fence: None,
            ..tty_commit(61, false)
        });
        log.gpu_times(|_| panic!("asked for a frame without a point"));
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             t_damage=7000000 outcome=submitted work_at_done=1 in_flight=1 vblank_seq=709 \
             in_fence=pending gpu_done=1 gpu_upload=1000 gpu_scene=250000 gpu_backdrop=30000 \
             gpu_encode=120000 gpu_capture=0 wakeups=0\n\
             seq=2 t_render=27000000 t_commit=28000000 t_frame_done=43000000 \
             t_damage=24000000 outcome=submitted work_at_done=1 in_flight=1 vblank_seq=710 \
             in_fence=pending gpu_done=1 gpu=unknown wakeups=0\n\
             seq=3 t_render=44000000 t_commit=45000000 t_frame_done=60000000 \
             t_damage=41000000 outcome=submitted work_at_done=1 in_flight=1 vblank_seq=711 \
             in_fence=pending gpu_done=1 gpu=pending wakeups=0\n\
             seq=4 t_render=61000000 outcome=skipped wakeups=0\n"
        );
    }

    /// J-2201: a submitted frame's line tells when the CPU saw the GPU complete its work
    /// (`t_gpu_done=`), read by its point before its vblank writes the line; a frame not
    /// seen complete leaves it out, and a line without a point asks nothing.
    #[test]
    fn a_line_tells_when_its_gpu_work_was_seen_done() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        let read = |point: GpuPoint| (point.get() == 9).then(|| at(13));
        for (n, t) in [(9, 10), (10, 27)] {
            log.frame(FrameReport {
                frame: None,
                point: Some(GpuPoint::new(n)),
                ..tty_commit(t, false)
            });
            log.gpu_done_seen(read);
            log.vblank(at(t + 16), Some(700 + n as u32), true, Some(true));
        }
        log.frame(FrameReport {
            outcome: StatsOutcome::Skipped,
            t_commit: None,
            in_flight: None,
            in_fence: None,
            ..tty_commit(44, false)
        });
        log.gpu_done_seen(|_| panic!("asked for a frame without a point"));
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             t_gpu_done=13000000 outcome=submitted work_at_done=1 in_flight=1 \
             vblank_seq=709 in_fence=pending gpu_done=1 wakeups=0\n\
             seq=2 t_render=27000000 t_commit=28000000 t_frame_done=43000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=710 in_fence=pending \
             gpu_done=1 wakeups=0\n\
             seq=3 t_render=44000000 outcome=skipped wakeups=0\n"
        );
    }

    /// M5a T1 (ADR-006's M5a addendum, 3): M4's offscreen passes follow the others, each
    /// only when the submission recorded it (a pass of no measurable time is still written).
    #[test]
    fn a_tty_line_carries_the_offscreen_pass_times_it_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        let us = Duration::from_micros;
        let times = koke_render::FrameTimes::Measured(koke_render::PassTimes {
            upload: us(1),
            scene: us(200),
            backdrop: Duration::ZERO,
            encode: us(100),
            capture: us(30),
            snapshot: Some(us(40)),
            layer: None,
            mip_gen: Some(Duration::ZERO),
            post: Some(us(50)),
            ..koke_render::PassTimes::default()
        });
        log.frame(FrameReport {
            point: Some(GpuPoint::new(9)),
            ..tty_commit(10, false)
        });
        log.gpu_times(|_| times);
        log.vblank(at(26), Some(709), true, Some(true));
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=709 in_fence=pending \
             gpu_done=1 gpu_upload=1000 gpu_scene=200000 gpu_backdrop=0 gpu_encode=100000 \
             gpu_capture=30000 gpu_snapshot=40000 gpu_mip_gen=0 gpu_post=50000 wakeups=0\n"
        );
    }

    /// m5b-plan E3 (6.4): the tone-mapped captures' time follows the offscreen passes, only
    /// when the submission tone-mapped one (`gpu_tone_map=`), and the color paths the
    /// submission's draws took close the times (`gpu_color=`, the paths joined by `+`), only
    /// when it took one.
    #[test]
    fn a_tty_line_carries_the_tone_map_time_and_the_color_paths() {
        use koke_render::ops::ColorPaths;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        let us = Duration::from_micros;
        let read = |point: GpuPoint| {
            let color = match point.get() {
                9 => ColorPaths {
                    decode: true,
                    yuv: true,
                    adapt: true,
                },
                10 => ColorPaths {
                    decode: false,
                    yuv: false,
                    adapt: true,
                },
                _ => ColorPaths::NONE,
            };
            koke_render::FrameTimes::Measured(koke_render::PassTimes {
                scene: us(200),
                post: Some(us(50)),
                tone_map: (point.get() == 9).then(|| us(60)),
                color,
                ..koke_render::PassTimes::default()
            })
        };
        for (n, t) in [(9, 10), (10, 27), (11, 44)] {
            log.frame(FrameReport {
                point: Some(GpuPoint::new(n)),
                ..tty_commit(t, false)
            });
            log.gpu_times(read);
            log.vblank(at(t + 16), Some(700 + n as u32), true, Some(true));
        }
        drop(log);
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].ends_with(
                " gpu_capture=0 gpu_post=50000 gpu_tone_map=60000 gpu_color=decode+yuv+adapt \
                 wakeups=0"
            ),
            "{text}"
        );
        assert!(
            lines[1].ends_with(" gpu_capture=0 gpu_post=50000 gpu_color=adapt wakeups=0"),
            "{text}"
        );
        assert!(
            lines[2].ends_with(" gpu_capture=0 gpu_post=50000 wakeups=0"),
            "{text}"
        );
    }

    /// M5a T3 (m5a-plan 3 の 20, 4.7): the line of an attempt whose start was planned tells
    /// the plan: the target, the class, the estimate (left out without one), the reason to
    /// start at once or `planned` and how much later the start was, an overload, and the
    /// refresh (fixed, or VRR's shortest interval). The plan is the next attempt's only.
    #[test]
    fn a_planned_line_tells_its_plan() {
        use koke_timing::{Generation, Grid, NowReason, Planned, Start};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        let fixed = Grid::Fixed {
            shown: Some(at(0)),
            refresh: Duration::from_nanos(6_944_444),
        };
        log.planned(StartRecord {
            planned: Planned {
                target: at(20),
                start: Start::At(at(14)),
                overload: false,
                generation: Generation::default(),
            },
            decided: at(9),
            class: CostClass::Composite,
            estimate: Some(Duration::from_millis(6)),
            grid: fixed,
        });
        log.frame(tty_commit(14, false));
        log.vblank(at(20), Some(3), true, Some(true));
        log.planned(StartRecord {
            planned: Planned {
                target: at(300),
                start: Start::Now(NowReason::NoHeadroom),
                overload: true,
                generation: Generation::default(),
            },
            decided: at(50),
            class: CostClass::Scanout,
            estimate: None,
            grid: Grid::Variable {
                shown: None,
                shortest: Duration::from_nanos(6_944_444),
            },
        });
        log.frame(tty_commit(50, false));
        log.vblank(at(66), Some(4), true, Some(true));
        log.frame(tty_commit(67, false));
        log.vblank(at(83), Some(5), false, Some(true));
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=14000000 t_commit=15000000 t_frame_done=20000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=3 in_fence=pending \
             gpu_done=1 target=20000000 class=composite estimate=6000000 start_reason=planned \
             start_offset=5000000 refresh=fixed interval=6944444 wakeups=0\n\
             seq=2 t_render=50000000 t_commit=51000000 t_frame_done=66000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=4 in_fence=pending \
             gpu_done=1 target=300000000 class=scanout start_reason=no-headroom overload=1 \
             refresh=variable interval=6944444 wakeups=0\n\
             seq=3 t_render=67000000 t_commit=68000000 t_frame_done=83000000 \
             outcome=submitted work_at_done=0 in_flight=1 vblank_seq=5 in_fence=pending \
             gpu_done=1 wakeups=0\n"
        );
        let names = [
            NowReason::Disabled,
            NowReason::Vrr,
            NowReason::Untrusted,
            NowReason::Cold,
            NowReason::AfterMiss,
            NowReason::NewPathKind,
            NowReason::NoHeadroom,
            NowReason::NotLater,
            NowReason::Sparse,
        ]
        .map(super::reason_name);
        assert_eq!(
            names,
            [
                "disabled",
                "vrr",
                "untrusted",
                "cold",
                "after-miss",
                "new-path-kind",
                "no-headroom",
                "not-later",
                "sparse"
            ]
        );
        assert_eq!(
            [
                CostClass::Composite,
                CostClass::CursorOnly,
                CostClass::Scanout
            ]
            .map(super::class_name),
            ["composite", "cursor-only", "scanout"]
        );
    }

    /// T2 (m5a-s9 3.3; ADR-006's M5a addendum S2, 1): a line tells when the earliest client
    /// commit and the earliest input its frame shows first came (`t_client_commit=`,
    /// `t_input=`), given before the attempt, and what its planes took (`primary=`,
    /// `overlays=<taken>/<wanted>`, `cursor=`), given once it is queued. The next attempt
    /// tells its own. A commit held for its client's fence tells how long it waited
    /// (`client_fence_wait=`, m5b-plan E3: the client's fence apart from kokeWM's GPU time).
    #[test]
    fn a_tty_line_tells_what_it_shows_first_and_its_planes() {
        use super::{CursorLine, PlaneLine};
        use crate::app::redraw::ClientCommit;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        log.shows_first(ClientCommit {
            at: at(5),
            input: Some(at(3)),
            fence_wait: Some(Duration::from_millis(2)),
        });
        log.frame(tty_commit(10, false));
        log.planes(PlaneLine {
            primary_scanout: true,
            overlays: (1, 2),
            cursor: CursorLine::Composited("HdrOutput"),
        });
        log.vblank(at(26), Some(700), true, Some(true));
        log.shows_first(ClientCommit {
            at: at(30),
            input: None,
            fence_wait: None,
        });
        log.frame(tty_commit(31, false));
        log.planes(PlaneLine {
            primary_scanout: false,
            overlays: (0, 0),
            cursor: CursorLine::NotTaken("Unknown"),
        });
        log.vblank(at(43), Some(701), false, Some(true));
        log.frame(tty_commit(44, false));
        log.planes(PlaneLine {
            primary_scanout: false,
            overlays: (0, 0),
            cursor: CursorLine::Plane,
        });
        log.vblank(at(60), Some(702), false, Some(true));
        log.frame(tty_commit(61, false));
        log.planes(PlaneLine {
            primary_scanout: false,
            overlays: (0, 1),
            cursor: CursorLine::Hidden,
        });
        log.flush();
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             t_client_commit=5000000 t_input=3000000 client_fence_wait=2000000 \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq=700 in_fence=pending gpu_done=1 primary=scanout \
             overlays=1/2 cursor=composited:HdrOutput wakeups=0\n\
             seq=2 t_render=31000000 t_commit=32000000 t_frame_done=43000000 \
             t_client_commit=30000000 outcome=submitted work_at_done=0 in_flight=1 \
             vblank_seq=701 in_fence=pending gpu_done=1 primary=composited overlays=0/0 \
             cursor=not-taken:Unknown wakeups=0\n\
             seq=3 t_render=44000000 t_commit=45000000 t_frame_done=60000000 \
             outcome=submitted work_at_done=0 in_flight=1 vblank_seq=702 in_fence=pending \
             gpu_done=1 primary=composited overlays=0/0 cursor=plane wakeups=0\n\
             seq=4 t_render=61000000 t_commit=62000000 outcome=submitted in_flight=1 \
             in_fence=pending primary=composited overlays=0/1 cursor=hidden wakeups=0\n"
        );
    }

    /// P0 (m5a-plan 4.10): a queued frame's line carries its id (`frame=`); a frame the GPU
    /// did no work for has no point, so no GPU time is asked for it, and its flip waits for
    /// nothing on the GPU.
    #[test]
    fn a_frame_without_gpu_work_writes_its_id_and_asks_no_gpu_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.log");
        let mut log = FrameLog::new(StatsWriter::create(&path).unwrap());
        log.frame(FrameReport {
            in_fence: Some(InFence::Signaled),
            frame: Some(FrameId(7)),
            ..tty_commit(10, false)
        });
        log.gpu_times(|_| panic!("asked for a frame without GPU work"));
        log.vblank(at(26), Some(709), false, Some(true));
        drop(log);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 \
             outcome=submitted frame=7 work_at_done=0 in_flight=1 vblank_seq=709 \
             in_fence=signaled gpu_done=1 wakeups=0\n"
        );
    }
}
