// SPDX-License-Identifier: GPL-3.0-or-later
//! How long an output's frames take from the start of their render to being ready to flip,
//! by the class of their cost (ADR-006 decision 9 and its M5a addendum, 2–4; m5a-plan 4.7).

use std::collections::VecDeque;
use std::ops::BitOr;
use std::time::Duration;

use koke_time::MonoTime;

/// How many frames of a class the estimate looks back on.
pub const ESTIMATE_WINDOW: usize = 60;
/// A window with fewer frames than this is cold: it estimates nothing.
pub const COLD_BELOW: usize = 30;
/// How many frames in a row without a GPU time make the estimate untrusted.
pub const UNTRUSTED_RUN: usize = 4;
/// A gap without renders longer than this cuts the windows: what the frames cost before it
/// says little of what they cost after it (the GPU's clocks went down, the caches cold).
pub const IDLE_CUT: Duration = Duration::from_millis(250);
/// What the estimate adds to the largest cost of its window: the margin the replay of Z14's
/// stats chose (`tests/replay.rs`; ADR-006's M5a addendum).
pub const ESTIMATE_MARGIN: Duration = Duration::from_millis(1);

/// What a frame's cost is made of, which the estimate keeps apart: the frames of one class
/// cost alike, those of different classes do not.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CostClass {
    /// The frame composites the scene on the GPU.
    Composite,
    /// Only the cursor plane moved: no GPU work, or the cursor's alone.
    CursorOnly,
    /// A client's buffer is scanned out: the GPU composites nothing, or little.
    Scanout,
}

/// What the GPU's timestamps said of a frame by the time its flip was handled.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GpuSample {
    /// The frame had no GPU work (a presented frame without a GPU point, ADR-028 decision 2).
    NoWork,
    /// The GPU's time of the frame, and the part of it the CPU spent waiting for the GPU
    /// within the frame's CPU time (counted once).
    Measured {
        /// From the frame's submission to its completion on the GPU, the time its
        /// submission queued included: until the completion the CPU saw, and no less than
        /// the frame's passes together ([`GpuSample::measured`]; ADR-006's M5a addendum, 3,
        /// and its addendum on J-2201).
        submit_to_done: Duration,
        /// How long the CPU waited for the GPU within the frame's CPU time.
        waited_in_cpu: Duration,
    },
    /// The GPU had not completed the frame when its times were read.
    Pending,
    /// The GPU writes no times, or they could not be read.
    Unknown,
}

impl GpuSample {
    /// The GPU's time of a frame submitted at `submitted` whose passes took `passes`: from
    /// the submission to the completion the CPU saw at `seen_done`, the time the submission
    /// waited for the GPU (behind other work on its queue, or the GPU's waking) included
    /// (J-2201). No less than the passes; the passes alone without a completion seen.
    pub fn measured(submitted: MonoTime, passes: Duration, seen_done: Option<MonoTime>) -> Self {
        let seen = seen_done.map_or(Duration::ZERO, |done| {
            done.saturating_duration_since(submitted)
        });
        Self::Measured {
            submit_to_done: passes.max(seen),
            waited_in_cpu: Duration::ZERO,
        }
    }
}

/// The heavy kinds of GPU path a frame used (M4's offscreen passes, and M5b's color paths:
/// m5b-plan E3, 6.4): a frame using a kind that none of the window's frames used may cost
/// more than any of them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PathKinds(u8);

impl PathKinds {
    /// No heavy path.
    pub const NONE: Self = Self(0);
    /// The snapshot passes.
    pub const SNAPSHOT: Self = Self(1);
    /// The layer passes.
    pub const LAYER: Self = Self(1 << 1);
    /// The mip generation.
    pub const MIP_GEN: Self = Self(1 << 2);
    /// The post-processing of the output's frame.
    pub const POST: Self = Self(1 << 3);
    /// The decode of a color-managed surface into the blend space.
    pub const DECODE: Self = Self(1 << 4);
    /// The sampling of a YCbCr surface's planes.
    pub const YUV: Self = Self(1 << 5);
    /// The adaptation of a window to the output.
    pub const ADAPT: Self = Self(1 << 6);
    /// The encode of a capture tone-mapped to SDR.
    pub const TONE_MAP: Self = Self(1 << 7);

    /// Whether every kind of `other` is one of these.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for PathKinds {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One frame of an output, as its flip told it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FrameSample {
    /// The class of the frame's cost.
    pub class: CostClass,
    /// When its render started.
    pub started: MonoTime,
    /// The CPU's time from the start of the render to the commit.
    pub cpu: Duration,
    /// The GPU's time.
    pub gpu: GpuSample,
    /// The heavy paths it used.
    pub kinds: PathKinds,
}

impl FrameSample {
    /// The frame's cost: its CPU time and its GPU time, less the CPU's wait for the GPU
    /// (counted once). `None` without a GPU time (pending or unknown): that is no cost of
    /// zero.
    pub fn cost(&self) -> Option<Duration> {
        match self.gpu {
            GpuSample::NoWork => Some(self.cpu),
            GpuSample::Measured {
                submit_to_done,
                waited_in_cpu,
            } => Some((self.cpu + submit_to_done).saturating_sub(waited_in_cpu)),
            GpuSample::Pending | GpuSample::Unknown => None,
        }
    }
}

/// Why the windows were emptied.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Cut {
    /// The output's mode changed.
    ModeChanged,
    /// The GPU device was rebuilt (ADR-021).
    Rebuilt,
    /// Whether VRR is applied changed.
    VrrChanged,
    /// No frame was rendered for longer than [`IDLE_CUT`].
    Idle,
}

/// Why there is no estimate: the frame starts at once.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NoEstimate {
    /// The class's window has fewer than [`COLD_BELOW`] frames, or no frame was rendered
    /// for longer than [`IDLE_CUT`].
    Cold,
    /// The last [`UNTRUSTED_RUN`] frames had no GPU time.
    Untrusted,
}

/// The estimate of one output's frames: for each [`CostClass`], the largest cost of its
/// last [`ESTIMATE_WINDOW`] frames whose GPU time was known, plus a margin.
///
/// Each frame is pushed once its flip told its GPU time, so that each estimate uses only
/// the times known when it is asked for.
#[derive(Clone, Debug)]
pub struct RenderEstimate {
    margin: Duration,
    windows: [VecDeque<Entry>; 3],
    /// The frames without a GPU time in a row, the last pushed included.
    untrusted_run: usize,
    /// The latest start of a frame pushed.
    last_start: Option<MonoTime>,
    last_cut: Option<Cut>,
}

/// A frame in a window.
#[derive(Copy, Clone, Debug)]
struct Entry {
    cost: Duration,
    kinds: PathKinds,
}

impl Default for RenderEstimate {
    fn default() -> Self {
        Self::new(ESTIMATE_MARGIN)
    }
}

impl RenderEstimate {
    /// An estimate with nothing in its windows, adding `margin` to their largest cost.
    pub fn new(margin: Duration) -> Self {
        Self {
            margin,
            windows: Default::default(),
            untrusted_run: 0,
            last_start: None,
            last_cut: None,
        }
    }

    /// Takes a frame whose flip told its GPU time. A frame started longer than [`IDLE_CUT`]
    /// after the one before cuts the windows first.
    pub fn push(&mut self, sample: FrameSample) {
        if self
            .last_start
            .is_some_and(|last| sample.started.saturating_duration_since(last) > IDLE_CUT)
        {
            self.cut(Cut::Idle);
        }
        self.last_start = self.last_start.max(Some(sample.started));
        let Some(cost) = sample.cost() else {
            self.untrusted_run += 1;
            return;
        };
        self.untrusted_run = 0;
        let window = &mut self.windows[slot(sample.class)];
        if window.len() == ESTIMATE_WINDOW {
            window.pop_front();
        }
        window.push_back(Entry {
            cost,
            kinds: sample.kinds,
        });
    }

    /// Empties the windows: what the frames cost before `why` says nothing of after it.
    pub fn cut(&mut self, why: Cut) {
        for window in &mut self.windows {
            window.clear();
        }
        self.untrusted_run = 0;
        self.last_cut = Some(why);
    }

    /// Why the windows were last emptied, if they were.
    pub fn last_cut(&self) -> Option<Cut> {
        self.last_cut
    }

    /// How long a frame of `class` starting at `now` takes to be ready to flip.
    pub fn estimate(&self, class: CostClass, now: MonoTime) -> Result<Duration, NoEstimate> {
        if self.untrusted_run >= UNTRUSTED_RUN {
            return Err(NoEstimate::Untrusted);
        }
        if self
            .last_start
            .is_some_and(|last| now.saturating_duration_since(last) > IDLE_CUT)
        {
            return Err(NoEstimate::Cold);
        }
        let window = &self.windows[slot(class)];
        if window.len() < COLD_BELOW {
            return Err(NoEstimate::Cold);
        }
        let largest = window.iter().map(|e| e.cost).max().unwrap_or_default();
        Ok(largest + self.margin)
    }

    /// Whether the window of `class` holds a frame of each of `kinds`: a frame that uses a
    /// kind it holds none of is not covered by its estimate.
    pub fn covers(&self, class: CostClass, kinds: PathKinds) -> bool {
        let seen = self.windows[slot(class)]
            .iter()
            .fold(PathKinds::NONE, |seen, e| seen | e.kinds);
        seen.contains(kinds)
    }
}

/// The window of `class`.
fn slot(class: CostClass) -> usize {
    match class {
        CostClass::Composite => 0,
        CostClass::CursorOnly => 1,
        CostClass::Scanout => 2,
    }
}
