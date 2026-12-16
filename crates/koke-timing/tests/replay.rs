// SPDX-License-Identifier: GPL-3.0-or-later
//! The replay that chooses the estimate's margin (m5a-plan 4.7 and 6.3; ADR-006's M5a
//! addendum, 12): a TTY stats file's frames through `RenderEstimate` and `StartPlan`, as if
//! the scheduler had planned their starts, counting for each margin the frames the plan
//! would have made miss.
//!
//! Every frame is planned at its render's start, as the app plans it: for the clock's
//! target, the first vblank after the start on the grid of the flip before it and the
//! mode's refresh, with the estimate of the frames whose flip came before that start (their
//! GPU times known then, and no others); a modeset cuts the estimate's windows and moves the
//! plan's generation first, as the mode change does. Nothing of the frame's own flip goes into
//! its plan. A frame that starts at once is seen as it flipped; one planned to start later
//! is seen at the first vblank at which it is ready (its start and its own cost), and no
//! sooner than it flipped: a later start makes no frame earlier. The plan sees each frame so
//! (`StartPlan::shown`). The due flips (the frame before found work at its flip, no modeset;
//! as `tty_report`'s) are counted: one misses when it is seen past half a refresh after the
//! vblank it was due at. The margin is the smallest of 0.5, 1, 1.5 and 2 ms whose misses are
//! at most 0.1 % of the due flips more than without the plan (cp-m5a-1-review C3-1–C3-3).
//!
//! Each frame is planned and scored at the fixed refresh of its mode: the modes are split at
//! the modesets, and a frame at a variable refresh (VRR) is neither (cp-m5a-3-review E2-3).
//!
//! The fixture is the first 1500 frames of Z14's baseline3 (DP-2 at 4K 144 Hz, headless;
//! `tests/fixtures/README.md`). The stats of S7a, S8 and S9a are not in git: the ignored
//! `replay_stats_files` replays the files `KOKE_TIMING_REPLAY` names.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{
    CostClass, Cut, ESTIMATE_MARGIN, FrameSample, GenerationChange, GpuSample, Grid, NowReason,
    PathKinds, Planned, RenderEstimate, Start, StartFacts, StartPlan,
};

const FIXTURE: &str = include_str!("fixtures/z14-dp2-144.stats.log");
const MARGINS_US: [u64; 4] = [500, 1000, 1500, 2000];
const REPLAY_VAR: &str = "KOKE_TIMING_REPLAY";
/// The refresh of the fixture's mode, 144 Hz (its lines plan nothing, so tell none).
const Z14_REFRESH: Duration = Duration::from_nanos(1_000_000_000 / 144);

/// A submitted frame of a stats file: what the replay reads of it.
#[derive(Clone, Debug)]
struct Frame {
    t_render: u64,
    t_commit: Option<u64>,
    flip: Option<u64>,
    vblank: Option<u64>,
    work_at_done: bool,
    modeset: bool,
    /// The GPU's time of its passes, `Err` with its sample when there is none.
    gpu: Result<u64, GpuSample>,
    /// When the CPU saw its GPU work complete (`t_gpu_done=`, J-2201): its GPU's time
    /// counts from its commit to then, the wait in the queue included.
    gpu_done: Option<u64>,
    /// The refresh of the mode, as a planned frame's line tells it (`refresh=fixed
    /// interval=`).
    interval: Option<u64>,
    /// The line tells a variable refresh (`refresh=variable`): VRR paced it, off any fixed
    /// grid.
    variable: bool,
}

impl Frame {
    fn sample(&self) -> Option<FrameSample> {
        let cpu = self.t_commit?.checked_sub(self.t_render)?;
        Some(FrameSample {
            class: CostClass::Composite,
            started: at(self.t_render),
            cpu: Duration::from_nanos(cpu),
            gpu: match self.gpu {
                Ok(ns) => GpuSample::measured(
                    at(self.t_commit?),
                    Duration::from_nanos(ns),
                    self.gpu_done.map(at),
                ),
                Err(sample) => sample,
            },
            kinds: PathKinds::NONE,
        })
    }
}

fn at(ns: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_nanos(ns))
}

/// The submitted frames of each head of a stats file, in the file's order.
fn heads(text: &str) -> BTreeMap<String, Vec<Frame>> {
    let mut heads: BTreeMap<String, Vec<Frame>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let fields: BTreeMap<&str, &str> = line
            .split_whitespace()
            .filter_map(|pair| pair.split_once('='))
            .collect();
        if fields.get("outcome") != Some(&"submitted") {
            continue;
        }
        let number = |key: &str| fields.get(key).and_then(|v| v.parse::<u64>().ok());
        let passes = [
            "gpu_upload",
            "gpu_scene",
            "gpu_backdrop",
            "gpu_encode",
            "gpu_capture",
            "gpu_snapshot",
            "gpu_layer",
            "gpu_mip_gen",
            "gpu_post",
        ];
        let gpu = match fields.get("gpu") {
            Some(&"pending") => Err(GpuSample::Pending),
            Some(_) => Err(GpuSample::Unknown),
            None if number("gpu_encode").is_some() => {
                Ok(passes.iter().filter_map(|key| number(key)).sum())
            }
            None => Err(GpuSample::Unknown),
        };
        let frame = Frame {
            t_render: number("t_render").expect("t_render"),
            t_commit: number("t_commit"),
            flip: number("t_frame_done"),
            vblank: number("vblank_seq"),
            work_at_done: fields.get("work_at_done") == Some(&"1"),
            modeset: fields.get("modeset") == Some(&"1"),
            gpu,
            gpu_done: number("t_gpu_done"),
            interval: (fields.get("refresh") == Some(&"fixed"))
                .then(|| number("interval"))
                .flatten(),
            variable: fields.get("refresh") == Some(&"variable"),
        };
        let head = fields.get("output").copied().unwrap_or("the head");
        heads.entry(head.to_owned()).or_default().push(frame);
    }
    heads
}

/// The median of the intervals per vblank of a head's flips (each with the one before it):
/// its mode's refresh, where the flips keep to the vblanks; `None` without two flips.
fn flip_interval(frames: &[Frame]) -> Option<Duration> {
    let mut steps: Vec<u64> = frames
        .windows(2)
        .filter_map(|w| {
            let step = w[1].vblank?.checked_sub(w[0].vblank?)?;
            let time = w[1].flip?.checked_sub(w[0].flip?)?;
            (step > 0).then(|| time / step)
        })
        .collect();
    steps.sort_unstable();
    steps
        .get(steps.len() / 2)
        .copied()
        .map(Duration::from_nanos)
}

/// A mode of a head: its frames from `from` (its first, the modeset into it but for the
/// first mode) up to the next mode's, and its refresh as read (`None` where nothing tells
/// it), with where it was read.
#[derive(Debug, PartialEq, Eq)]
struct ModeRun {
    from: usize,
    refresh: Option<Duration>,
    read: &'static str,
}

/// The modes of a head's frames, split at each modeset (cp-m5a-3-review E2-3): the refresh of
/// each as the planned frames' lines at a fixed refresh tell it; for a mode without them (a
/// file written before the plans) the median of its flips' intervals at a fixed refresh
/// stands for it.
fn mode_runs(frames: &[Frame]) -> Vec<ModeRun> {
    let mut starts: Vec<usize> = std::iter::once(0)
        .chain((1..frames.len()).filter(|&i| frames[i].modeset))
        .collect();
    starts.dedup();
    let ends = starts.iter().skip(1).copied().chain([frames.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&from, to)| {
            let run = &frames[from..to];
            match run.iter().find_map(|f| f.interval) {
                Some(ns) => ModeRun {
                    from,
                    refresh: Some(Duration::from_nanos(ns)),
                    read: "interval=",
                },
                None => {
                    let fixed: Vec<Frame> = run.iter().filter(|f| !f.variable).cloned().collect();
                    ModeRun {
                        from,
                        refresh: flip_interval(&fixed),
                        read: "the flips' median",
                    }
                }
            }
        })
        .collect()
}

/// The fixed refresh each frame is planned and scored at: its own line's, else its mode's
/// ([`mode_runs`]); `None` for a frame at a variable refresh, which no fixed grid paces.
fn frame_refreshes(frames: &[Frame]) -> Vec<Option<Duration>> {
    let runs = mode_runs(frames);
    frames
        .iter()
        .enumerate()
        .map(|(i, frame)| {
            if frame.variable {
                return None;
            }
            frame.interval.map(Duration::from_nanos).or_else(|| {
                runs.iter()
                    .rev()
                    .find(|run| run.from <= i)
                    .and_then(|run| run.refresh)
            })
        })
        .collect()
}

/// What the replay of one head at one margin found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Replayed {
    due: usize,
    /// The due flips that missed without the plan.
    missed: usize,
    /// The due flips the plan would have started later.
    delayed: usize,
    /// The due flips that would have missed with the plan.
    would_miss: usize,
    /// Of those, the flips that did not miss without the plan.
    new_misses: usize,
    /// The due flips that start at once, by reason (`NotLater` also for a render that began
    /// after its vblank).
    at_once: BTreeMap<String, usize>,
    /// How much later the delayed frames would have started, in µs, sorted.
    later_us: Vec<u64>,
    /// The plan of each frame planned, by its index.
    plans: Vec<(usize, Planned)>,
}

impl Replayed {
    /// Whether the plan's misses are at most 0.1 % of the due flips more than without it.
    fn within_budget(&self) -> bool {
        (self.would_miss - self.missed) * 1000 <= self.due
    }
}

/// Replays `frames` (one head's) at `margin`, each frame on the grid of its fixed refresh
/// ([`frame_refreshes`]); a frame at a variable refresh is not planned nor scored.
fn replay(frames: &[Frame], margin: Duration) -> Replayed {
    let mut estimate = RenderEstimate::new(margin);
    let mut plan = StartPlan::default();
    let facts = StartFacts {
        predictive: true,
        new_path_kind: false,
    };
    let refreshes = frame_refreshes(frames);
    let mut r = Replayed::default();
    let mut pushed = 0;
    for i in 1..frames.len() {
        let (before, frame) = (&frames[i - 1], &frames[i]);
        let now = frame.t_render;
        while pushed < i {
            let Some(flip) = frames[pushed].flip else {
                pushed += 1;
                continue;
            };
            if flip > now {
                break;
            }
            if let Some(sample) = frames[pushed].sample() {
                estimate.push(sample);
            }
            pushed += 1;
        }
        if frame.modeset {
            estimate.cut(Cut::ModeChanged);
            plan.change(GenerationChange::Mode);
        }
        let (Some(flip_before), Some(flip), Some(refresh)) =
            (before.flip, frame.flip, refreshes[i])
        else {
            continue;
        };
        let refresh_ns = u64::try_from(refresh.as_nanos()).unwrap_or(u64::MAX).max(1);
        let vblank_after = |t: u64| vblank_at_or_after(flip_before, refresh_ns, t);
        let target = vblank_after(now.saturating_add(1));
        let grid = Grid::Fixed {
            shown: Some(at(flip_before)),
            refresh,
        };
        let estimated = estimate.estimate(CostClass::Composite, at(now));
        let planned = plan.decide(at(target), at(now), grid, estimated, facts);
        r.plans.push((i, planned));
        let seen = match planned.start {
            Start::At(start) => {
                let start = ns(start);
                let ready = frame
                    .sample()
                    .and_then(|s| s.cost())
                    .map_or(ns(planned.target).saturating_add(1), |cost| {
                        start.saturating_add(u64::try_from(cost.as_nanos()).unwrap_or(u64::MAX))
                    });
                vblank_after(ready).max(flip)
            }
            Start::Now(_) => flip,
        };
        plan.shown(at(seen));

        let (Some(vblank_before), Some(vblank)) = (before.vblank, frame.vblank) else {
            continue;
        };
        let step = vblank.saturating_sub(vblank_before);
        if !before.work_at_done || frame.modeset || step == 0 {
            continue;
        }
        r.due += 1;
        let missed = step >= 2;
        r.missed += usize::from(missed);
        let due = flip_before.saturating_add(refresh_ns);
        match planned.start {
            Start::At(start) => {
                r.delayed += 1;
                r.later_us.push(
                    u64::try_from(start.saturating_duration_since(at(now)).as_micros())
                        .unwrap_or(u64::MAX),
                );
                let would_miss = missed || at(seen) > grid.miss_after(at(due));
                r.would_miss += usize::from(would_miss);
                r.new_misses += usize::from(would_miss && !missed);
            }
            Start::Now(reason) => {
                *r.at_once.entry(reason_name(reason)).or_default() += 1;
                r.would_miss += usize::from(missed);
            }
        }
    }
    r.later_us.sort_unstable();
    r
}

/// The first vblank at or after `t` on the grid of the flip at `flip` and a refresh of
/// `refresh_ns`, one refresh after the flip at the earliest.
fn vblank_at_or_after(flip: u64, refresh_ns: u64, t: u64) -> u64 {
    let refreshes = t.saturating_sub(flip).div_ceil(refresh_ns).max(1);
    flip.saturating_add(refreshes.saturating_mul(refresh_ns))
}

fn ns(t: MonoTime) -> u64 {
    u64::try_from(t.since_origin().as_nanos()).unwrap_or(u64::MAX)
}

fn reason_name(reason: NowReason) -> String {
    format!("{reason:?}")
}

/// The smallest margin within the budget, if one is.
fn chosen(results: &[(Duration, Replayed)]) -> Option<Duration> {
    results
        .iter()
        .find(|(_, r)| r.within_budget())
        .map(|&(margin, _)| margin)
}

fn replay_margins(frames: &[Frame]) -> Vec<(Duration, Replayed)> {
    MARGINS_US
        .iter()
        .map(|&us| {
            let margin = Duration::from_micros(us);
            (margin, replay(frames, margin))
        })
        .collect()
}

/// A line of the table of one margin's replay.
fn row(margin: Duration, r: &Replayed) -> String {
    let p = |q: usize| {
        r.later_us
            .get((r.later_us.len().max(1) - 1) * q / 100)
            .copied()
    };
    format!(
        "margin {:.1} ms: due {}, missed without {}, delayed {}, would miss {} ({} new), \
         within 0.1 %: {}, at once {:?}, later by p50 {:?} p99 {:?} µs",
        margin.as_secs_f64() * 1e3,
        r.due,
        r.missed,
        r.delayed,
        r.would_miss,
        r.new_misses,
        r.within_budget(),
        r.at_once,
        p(50),
        p(99),
    )
}

/// The fixture's counts at each margin (L0, the regression of the replay), and the margin
/// they choose: the estimate's default margin.
#[test]
fn the_replay_of_z14_chooses_the_margin() {
    let heads = heads(FIXTURE);
    let frames = &heads["DP-2"];
    assert_eq!(frames.len(), 1500);
    assert_eq!(
        mode_runs(frames),
        [ModeRun {
            from: 0,
            refresh: Some(Z14_REFRESH),
            read: "the flips' median"
        }],
        "one mode, whose flips keep to it"
    );
    let results = replay_margins(frames);
    for (margin, r) in &results {
        println!("{}", row(*margin, r));
    }
    let counts: Vec<(usize, usize, usize, usize, usize)> = results
        .iter()
        .map(|(_, r)| (r.due, r.missed, r.delayed, r.would_miss, r.new_misses))
        .collect();
    assert_eq!(counts, EXPECTED);
    assert_eq!(chosen(&results), Some(ESTIMATE_MARGIN));
}

/// The fixture's (due, missed without the plan, delayed, would miss, new misses) at 0.5, 1,
/// 1.5 and 2 ms.
/// 1 ms is the smallest margin that adds no miss (0.5 ms adds 3, 0.2 % of the 1494).
const EXPECTED: [(usize, usize, usize, usize, usize); 4] = [
    (1494, 23, 891, 26, 3),
    (1494, 23, 452, 23, 0),
    (1494, 23, 45, 23, 0),
    (1494, 23, 4, 23, 0),
];

/// The replay of the stats files `KOKE_TIMING_REPLAY` names (`:` between them; S7a's, S8's
/// and S9a's stats are not in git), each head on its own: the table of each margin and the
/// margin chosen, for ADR-006's M5a addendum.
#[test]
#[ignore = "reads the stats files named by KOKE_TIMING_REPLAY (m5a-plan 6.3)"]
fn replay_stats_files() {
    let Some(files) = std::env::var_os(REPLAY_VAR) else {
        eprintln!("skipped: {REPLAY_VAR} names no stats file (several: ':')");
        return;
    };
    for path in std::env::split_paths(&files) {
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        for (head, frames) in heads(&text) {
            if frames.len() < 2 {
                continue;
            }
            let modes: Vec<String> = mode_runs(&frames)
                .iter()
                .map(|run| format!("from frame {}: {:?} ({})", run.from, run.refresh, run.read))
                .collect();
            let results = replay_margins(&frames);
            println!("{} {head} (modes {}):", path.display(), modes.join(", "));
            for (margin, r) in &results {
                println!("  {}", row(*margin, r));
            }
            println!("  chosen: {:?}", chosen(&results));
        }
    }
}

/// The refresh of the synthetic heads' mode, 144 Hz.
const SYNTH_REFRESH_NS: u64 = 1_000_000_000 / 144;
/// How long after the flip before it a synthetic frame starts, unless told otherwise.
const LEAD_NS: u64 = 100_000;
const MS: u64 = 1_000_000;

/// A synthetic head at 144 Hz from each frame's (lead, cost): it starts `lead` after the
/// flip before it, costs `cost` of CPU (a measured GPU time of zero) and flips at the first
/// vblank of the grid at which it is ready (after the flip before it). Each frame found work
/// at its flip, none is a modeset.
fn synth(frames: &[(u64, u64)]) -> Vec<Frame> {
    synth_on(frames, SYNTH_REFRESH_NS, 1000)
}

/// [`synth`] in a mode of `refresh_ns`, the frame before the first flipping at vblank
/// `first_vblank` of its grid.
fn synth_on(frames: &[(u64, u64)], refresh_ns: u64, first_vblank: u64) -> Vec<Frame> {
    let mut flip = first_vblank * refresh_ns;
    frames
        .iter()
        .map(|&(lead, cost)| {
            let t_render = flip + lead;
            let ready = t_render + cost;
            let vblank = ready.div_ceil(refresh_ns).max(flip / refresh_ns + 1);
            flip = vblank * refresh_ns;
            Frame {
                t_render,
                t_commit: Some(ready),
                flip: Some(flip),
                vblank: Some(vblank),
                work_at_done: true,
                modeset: false,
                gpu: Ok(0),
                gpu_done: None,
                interval: None,
                variable: false,
            }
        })
        .collect()
}

/// `n` frames of 1 ms each.
fn steady(n: usize) -> Vec<(u64, u64)> {
    vec![(LEAD_NS, MS); n]
}

fn synth_replay(frames: &[Frame]) -> Replayed {
    replay(frames, ESTIMATE_MARGIN)
}

/// The plan of frame `i`.
fn plan_of(r: &Replayed, i: usize) -> Planned {
    r.plans
        .iter()
        .find(|&&(at, _)| at == i)
        .map(|&(_, planned)| planned)
        .unwrap_or_else(|| panic!("frame {i} was not planned: {:?}", r.plans))
}

/// cp-m5a-1-review C3-1: a frame is planned from what was known at its start: its target is
/// the vblank after the flip before it (the mode's refresh later), whenever it flipped
/// itself. Two heads that differ only in the time of one frame's own flip plan it alike.
#[test]
fn a_frames_plan_reads_no_flip_after_its_start() {
    let on_time = synth(&steady(45));
    let mut late = on_time.clone();
    late[40].flip = late[40].flip.map(|flip| flip + 300_000);

    let (a, b) = (synth_replay(&on_time), synth_replay(&late));

    assert_eq!(plan_of(&a, 40), plan_of(&b, 40));
    assert_eq!(
        plan_of(&a, 40).target,
        at(on_time[39].flip.expect("a flip") + SYNTH_REFRESH_NS)
    );
}

/// J-2201: a line that tells when its GPU work was seen complete (`t_gpu_done=`) costs its
/// commit and the GPU's time to then, the wait in the queue included: frames of 1 ms to
/// their commits, each seen complete 2 ms after it, plan their starts 3 ms and the margin
/// before their targets, not 1 ms and the margin.
#[test]
fn a_lines_gpu_time_counts_to_the_completion_seen() {
    let mut frames = synth(&steady(45));
    for frame in &mut frames {
        frame.gpu_done = frame.t_commit.map(|commit| commit + 2 * MS);
    }

    let planned = plan_of(&synth_replay(&frames), 40);

    let lead = Duration::from_nanos(3 * MS) + ESTIMATE_MARGIN;
    assert_eq!(
        planned.start,
        Start::At(at(
            ns(planned.target) - u64::try_from(lead.as_nanos()).expect("ns")
        ))
    );
}

/// cp-m5a-1-review C3-2: a modeset empties the estimate's windows, as the mode change does
/// in the app: the frame after it starts at once, cold, and the modeset is not counted.
#[test]
fn the_frame_after_a_modeset_is_cold() {
    let mut frames = synth(&steady(45));
    frames[42].modeset = true;

    let r = synth_replay(&frames);

    assert_eq!(plan_of(&r, 43).start, Start::Now(NowReason::Cold));
    assert_eq!(r.due, 43, "neither the first frame nor the modeset is due");
}

/// cp-m5a-1-review C3-2: a frame after an idle flip (none found work) is no due flip, but it
/// is planned and seen all the same: when it missed, the next starts at once (`AfterMiss`).
#[test]
fn a_miss_after_an_idle_flip_starts_the_next_frame_at_once() {
    let mut specs = steady(42);
    specs[40] = (3 * MS, 9 * MS);
    let mut frames = synth(&specs);
    frames[39].work_at_done = false;

    let r = synth_replay(&frames);

    assert_eq!(plan_of(&r, 41).start, Start::Now(NowReason::AfterMiss));
    assert_eq!(r.at_once.get("AfterMiss"), Some(&1));
}

/// cp-m5a-1-review C3-3: a target kept past the frame's vblank (targets never decrease) makes
/// a delayed frame miss that vblank even when its cost is within its estimate. A large cost
/// at the start of the window raises the targets a refresh and more ahead; once it leaves
/// the window, the estimate falls, and the next frame, delayed to the kept target, is a new
/// miss.
#[test]
fn a_frame_delayed_past_its_vblank_by_a_kept_target_is_a_new_miss() {
    let mut specs = steady(68);
    specs[5] = (LEAD_NS, 18 * MS);
    let frames = synth(&specs);

    let r = synth_replay(&frames);

    let kept = plan_of(&r, 66);
    assert!(
        kept.target > at(frames[65].flip.expect("a flip") + SYNTH_REFRESH_NS),
        "{kept:?}"
    );
    assert!(matches!(kept.start, Start::At(_)), "{kept:?}");
    assert_eq!(r.new_misses, 1, "{}", row(ESTIMATE_MARGIN, &r));
}

/// C3-1: a file whose planned frames tell their fixed refresh is replayed at it, not at its
/// flips' median.
#[test]
fn the_mode_refresh_is_what_the_planned_lines_tell() {
    let line = |seq: u64, t: u64, vblank: u64, refresh: &str| {
        format!(
            "output=DP-1 seq={seq} t_render={t} t_commit={} t_frame_done={} outcome=submitted \
             work_at_done=1 vblank_seq={vblank} gpu_encode=1 {refresh}\n",
            t + 1,
            t + 30_000_000,
        )
    };
    let planned = [
        line(1, 0, 10, "refresh=fixed interval=16666667"),
        line(2, 30_000_000, 12, "refresh=fixed interval=16666667"),
    ]
    .concat();
    let unplanned = [line(1, 0, 10, ""), line(2, 30_000_000, 12, "")].concat();

    let heads_of = |text: &str| heads(text).remove("DP-1").expect("DP-1");
    assert_eq!(
        mode_runs(&heads_of(&planned)),
        [ModeRun {
            from: 0,
            refresh: Some(Duration::from_nanos(16_666_667)),
            read: "interval="
        }]
    );
    assert_eq!(
        mode_runs(&heads_of(&unplanned)),
        [ModeRun {
            from: 0,
            refresh: Some(Duration::from_nanos(15_000_000)),
            read: "the flips' median"
        }]
    );
}

/// The refresh of a 60 Hz mode.
const SYNTH_60_NS: u64 = 1_000_000_000 / 60;

/// A synthetic head at 144 Hz for 45 frames, then a modeset to 60 Hz and 45 frames there,
/// each line telling its mode's refresh (`refresh=fixed interval=`).
fn synth_144_then_60() -> Vec<Frame> {
    let mut frames = synth(&steady(45));
    for frame in &mut frames {
        frame.interval = Some(SYNTH_REFRESH_NS);
    }
    let last = frames.last().and_then(|f| f.flip).expect("a flip");
    let mut at_60 = synth_on(&steady(45), SYNTH_60_NS, last / SYNTH_60_NS + 1);
    at_60[0].modeset = true;
    for frame in &mut at_60 {
        frame.interval = Some(SYNTH_60_NS);
    }
    frames.extend(at_60);
    frames
}

/// cp-m5a-3-review E2-3: the frames after a modeset to another refresh (144 Hz to 60 Hz)
/// are planned and scored on the new mode's grid: a frame's target is the new refresh after
/// the flip before it, not the old one.
#[test]
fn the_frames_after_a_modeset_are_planned_at_the_new_refresh() {
    let frames = synth_144_then_60();

    let r = synth_replay(&frames);

    for i in [47, 60, 89] {
        let before = frames[i - 1].flip.expect("a flip");
        assert_eq!(plan_of(&r, i).target, at(before + SYNTH_60_NS), "frame {i}");
    }
    assert_eq!(
        plan_of(&r, 30).target,
        at(frames[29].flip.expect("a flip") + SYNTH_REFRESH_NS)
    );
}

/// cp-m5a-3-review E2-3: a file's modes are split at its modesets, each with its own
/// refresh, as its lines tell it or, without them, as its flips keep to it.
#[test]
fn a_files_modes_are_split_at_its_modesets() {
    let told = synth_144_then_60();
    let mut untold = told.clone();
    for frame in &mut untold {
        frame.interval = None;
    }

    for (frames, read) in [(told, "interval="), (untold, "the flips' median")] {
        assert_eq!(
            mode_runs(&frames),
            [
                ModeRun {
                    from: 0,
                    refresh: Some(Duration::from_nanos(SYNTH_REFRESH_NS)),
                    read
                },
                ModeRun {
                    from: 45,
                    refresh: Some(Duration::from_nanos(SYNTH_60_NS)),
                    read
                },
            ]
        );
    }
}

/// cp-m5a-3-review E2-3: the frames VRR paced (`refresh=variable`) are on no fixed grid: they
/// are neither planned nor scored, and the mode's refresh is read from its other frames.
#[test]
fn frames_at_a_variable_refresh_are_neither_planned_nor_scored() {
    let mut frames = synth(&steady(60));
    for frame in &mut frames[40..50] {
        frame.variable = true;
    }

    let r = synth_replay(&frames);

    assert!(
        r.plans.iter().all(|&(i, _)| !(40..50).contains(&i)),
        "{:?}",
        r.plans
    );
    assert_eq!(
        r.due, 49,
        "the 59 frames after the first but the 10 at a variable refresh"
    );
}
