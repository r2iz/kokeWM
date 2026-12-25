// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame lines kokewm writes with `--stats FILE`: logfmt, one line per present attempt,
//! times in CLOCK_MONOTONIC nanoseconds, absent values left out. The nested mode adds the
//! number of the host commit ([`NestedFrameLine`]), the TTY mode the fields of the commit's
//! flip ([`Flip`]). The TTY's heads write one file, each line naming its head's output and
//! each head counting its own `seq` (M2). A TTY frame whose start was planned (M5a T2) tells
//! its plan ([`Plan`]).

use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;

/// How a present attempt ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Submitted,
    Skipped,
    Exhausted,
    Bufferless,
}

/// One frame line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameLine {
    pub(crate) seq: u64,
    pub(crate) t_render: u64,
    /// When the commit went to the host, if one did.
    pub(crate) t_commit: Option<u64>,
    /// When the host's frame done for this commit arrived, if it did before the next frame.
    pub(crate) t_frame_done: Option<u64>,
    pub(crate) outcome: Outcome,
    /// The configure serial the commit acked.
    pub(crate) ack: Option<u32>,
    /// Whether the frame done found work: damage, or clients waiting for a frame callback.
    pub(crate) work_at_done: Option<bool>,
    /// For a submitted frame: the frames the GPU had not completed, this one included.
    pub(crate) in_flight: Option<u32>,
    /// Event loop wakeups since the previous line's frame.
    pub(crate) wakeups: u64,
}

/// What the IN_FENCE_FD of a TTY commit was (`in_fence=`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum InFence {
    /// A sync_file of a frame the GPU had not completed.
    Pending,
    /// A signaled sync_file, or -1 for a frame the GPU had completed.
    Signaled,
    /// -1 for a frame the GPU had not completed: the display waited for the frame's implicit
    /// write fence instead.
    Implicit,
}

/// The fields a TTY frame line adds: the commit to the display and its flip.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flip {
    /// The CRTC's vblank sequence number at the flip, if its event came with one.
    pub(crate) vblank_seq: Option<u32>,
    /// What the commit's IN_FENCE_FD was, for a submitted frame.
    pub(crate) in_fence: Option<InFence>,
    /// Whether the commit re-applied the whole state (`modeset=1`).
    pub(crate) modeset: bool,
    /// Whether the GPU had completed the frame when its flip was reported.
    pub(crate) gpu_done: Option<bool>,
    /// When the frame's first damage came, after the frame before began (m3-plan 3 の 52).
    pub(crate) t_damage: Option<u64>,
    /// The GPU time of the frame's passes, when measured (m3-plan Z3; `gpu=unknown` or
    /// `gpu=pending` is none).
    pub(crate) gpu: Option<GpuPasses>,
    /// The plan of the frame's start, if it was planned (m5a-plan 4.7).
    pub(crate) plan: Option<Plan>,
    /// When the earliest client commit the frame shows first was made (`t_client_commit=`;
    /// m5a-plan T2): the start of the commit-to-shown latency the scheduler's A/B judges
    /// (2.1 の 8).
    pub(crate) t_client_commit: Option<u64>,
    /// When the earliest input the frame shows first came (`t_input=`; T2).
    pub(crate) t_input: Option<u64>,
    /// When kokeWM first saw the GPU complete the frame (`t_gpu_done=`; J-2201): from
    /// `t_commit`, the GPU's time with the wait of its submission in the queue.
    pub(crate) t_gpu_done: Option<u64>,
    /// The longest a commit the frame shows first was held for its client's fence, in ns
    /// (`client_fence_wait=`; m5b-plan E3): in the loop, not in kokeWM's GPU time.
    pub(crate) client_fence_wait: Option<u64>,
}

/// The GPU time of each pass of a frame, in ns (`gpu_upload`, `gpu_scene`, `gpu_backdrop`,
/// `gpu_encode`; m3-plan Z3; and, when written, `gpu_capture` (C2), M4's offscreen passes
/// `gpu_snapshot`, `gpu_layer`, `gpu_mip_gen`, `gpu_post` (M5a T1) and M5b's tone-mapped
/// captures `gpu_tone_map` (m5b-plan E3)): 0 when not written.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GpuPasses {
    pub(crate) upload: u64,
    pub(crate) scene: u64,
    pub(crate) backdrop: u64,
    pub(crate) encode: u64,
    pub(crate) capture: u64,
    pub(crate) snapshot: u64,
    pub(crate) layer: u64,
    pub(crate) mip_gen: u64,
    pub(crate) post: u64,
    pub(crate) tone_map: u64,
}

impl GpuPasses {
    /// The passes together: the frame's GPU time.
    pub(crate) fn total(self) -> u64 {
        self.upload
            + self.scene
            + self.backdrop
            + self.encode
            + self.capture
            + self.snapshot
            + self.layer
            + self.mip_gen
            + self.post
            + self.tone_map
    }
}

/// The plan of a frame's start (m5a-plan 4.7; kokewm-core's `app::stats::StartRecord`): its
/// target, the class of its cost and its estimate, why it started at once (or `planned`) and
/// how much later a planned start was, an overload, and the output's refresh.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The target presentation time (`target=`).
    pub(crate) target: u64,
    /// The cost's class (`class=`).
    pub(crate) class: &'static str,
    /// The estimate the plan used, ns (`estimate=`), if there was one.
    pub(crate) estimate: Option<u64>,
    /// `planned`, or why the start was at once (`start_reason=`).
    pub(crate) start_reason: &'static str,
    /// How much later than the decision a planned start was, ns (`start_offset=`).
    pub(crate) start_offset: Option<u64>,
    /// The estimate was beyond the simulation's longest step (`overload=1`).
    pub(crate) overload: bool,
    /// The output's refresh (`refresh=` and `interval=`).
    pub(crate) refresh: Refresh,
}

/// An output's refresh as a plan saw it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refresh {
    /// A fixed refresh, ns.
    Fixed(u64),
    /// VRR, applied: the shortest interval, ns.
    Variable(u64),
}

/// The classes of a plan's cost.
const CLASSES: [&str; 3] = ["composite", "cursor-only", "scanout"];
/// The reasons of a plan's start: `planned`, or why it was at once.
pub(crate) const START_REASONS: [&str; 10] = [
    "planned",
    "disabled",
    "vrr",
    "untrusted",
    "cold",
    "after-miss",
    "new-path-kind",
    "no-headroom",
    "not-later",
    "sparse",
];

impl Plan {
    /// Under VRR, the time after which the frame missed its target: its shortest interval
    /// after it (m5a-plan 3 の 20). None at a fixed refresh, whose misses are the vblanks'.
    pub(crate) fn vrr_miss_after(&self) -> Option<u64> {
        match self.refresh {
            Refresh::Fixed(_) => None,
            Refresh::Variable(shortest) => Some(self.target + shortest),
        }
    }
}

/// One frame line of the nested mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NestedFrameLine {
    pub(crate) frame: FrameLine,
    /// The number of the host commit the frame made, if it made one: the `commit=N` of
    /// kokewm's `host frame done` log lines (`seq` also counts the attempts that commit
    /// nothing).
    pub(crate) host_commit: Option<u64>,
}

/// One frame line of the TTY mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TtyFrameLine {
    pub(crate) frame: FrameLine,
    pub(crate) flip: Flip,
    /// The head's output it is of (`output=`), when several heads write the file (M2).
    pub(crate) output: Option<String>,
    /// Which time its head was driven, from 0: a head driven again after its monitor went
    /// and came (M2 O4) writes its lines anew from `seq=1`.
    pub(crate) instance: usize,
}

/// Reads the stats file at `path`.
///
/// # Panics
/// If it cannot be read or has a malformed line.
pub(crate) fn read(path: &Path) -> Vec<FrameLine> {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Parses frame lines, in `seq` order.
pub(crate) fn parse(text: &str) -> Result<Vec<FrameLine>, String> {
    let mut lines = parse_lines(text, FrameLine::from_fields)?;
    lines.sort_by_key(|l| l.seq);
    Ok(lines)
}

/// Parses the frame lines of the nested mode, in `seq` order.
pub(crate) fn parse_nested(text: &str) -> Result<Vec<NestedFrameLine>, String> {
    let mut lines = parse_lines(text, |fields| {
        Ok(NestedFrameLine {
            frame: FrameLine::from_fields(fields)?,
            host_commit: fields.number("host_commit")?,
        })
    })?;
    lines.sort_by_key(|l| l.frame.seq);
    Ok(lines)
}

/// Parses the frame lines of the TTY mode, in `seq` order (the heads' lines interleaved).
pub(crate) fn parse_tty(text: &str) -> Result<Vec<TtyFrameLine>, String> {
    let mut lines = parse_lines(text, |fields| {
        let output = match fields.get("output") {
            Some("") => return Err("an empty output=".to_owned()),
            output => output.map(str::to_owned),
        };
        Ok(TtyFrameLine {
            frame: FrameLine::from_fields(fields)?,
            flip: Flip::from_fields(fields)?,
            output,
            instance: 0,
        })
    })?;
    // Each head's lines in the file's order: a `seq` that does not grow starts its next
    // instance.
    let mut last: Vec<(Option<String>, usize, u64)> = Vec::new();
    for line in &mut lines {
        match last.iter_mut().find(|(output, ..)| *output == line.output) {
            Some((_, instance, seq)) => {
                if line.frame.seq <= *seq {
                    *instance += 1;
                }
                *seq = line.frame.seq;
                line.instance = *instance;
            }
            None => last.push((line.output.clone(), 0, line.frame.seq)),
        }
    }
    lines.sort_by_key(|l| (l.instance, l.frame.seq));
    Ok(lines)
}

/// Parses each line of `text` with `line`; an error names the first malformed line.
fn parse_lines<T>(
    text: &str,
    line: impl Fn(&Fields<'_>) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    text.lines()
        .enumerate()
        .map(|(n, text)| {
            Fields::of(text)
                .and_then(|fields| line(&fields))
                .map_err(|e| format!("line {}: {e}: {text}", n + 1))
        })
        .collect()
}

impl FrameLine {
    fn from_fields(fields: &Fields<'_>) -> Result<Self, String> {
        let outcome = match fields.get("outcome") {
            Some("submitted") => Outcome::Submitted,
            Some("skipped") => Outcome::Skipped,
            Some("exhausted") => Outcome::Exhausted,
            Some("bufferless") => Outcome::Bufferless,
            other => return Err(format!("bad outcome {other:?}")),
        };
        Ok(Self {
            seq: fields.required("seq")?,
            t_render: fields.required("t_render")?,
            t_commit: fields.number("t_commit")?,
            t_frame_done: fields.number("t_frame_done")?,
            outcome,
            ack: fields.number("ack")?,
            work_at_done: fields.flag("work_at_done")?,
            in_flight: fields.number("in_flight")?,
            wakeups: fields.required("wakeups")?,
        })
    }
}

impl Flip {
    fn from_fields(fields: &Fields<'_>) -> Result<Self, String> {
        let in_fence = match fields.get("in_fence") {
            None => None,
            Some("pending") => Some(InFence::Pending),
            Some("signaled") => Some(InFence::Signaled),
            Some("implicit") => Some(InFence::Implicit),
            Some(other) => return Err(format!("bad in_fence={other}")),
        };
        // kokewm writes `modeset` only when true.
        let modeset = match fields.get("modeset") {
            None => false,
            Some("1") => true,
            Some(other) => return Err(format!("bad modeset={other}")),
        };
        Ok(Self {
            vblank_seq: fields.number("vblank_seq")?,
            in_fence,
            modeset,
            gpu_done: fields.flag("gpu_done")?,
            t_damage: fields.number("t_damage")?,
            gpu: gpu_passes(fields)?,
            plan: plan(fields)?,
            t_client_commit: fields.number("t_client_commit")?,
            t_input: fields.number("t_input")?,
            t_gpu_done: fields.number("t_gpu_done")?,
            client_fence_wait: fields.number("client_fence_wait")?,
        })
    }
}

/// A line's plan, if it has a target; then its class, start reason, refresh and interval
/// are required.
fn plan(fields: &Fields<'_>) -> Result<Option<Plan>, String> {
    let Some(target) = fields.number("target")? else {
        return Ok(None);
    };
    let named = |key: &str, names: &[&'static str]| -> Result<&'static str, String> {
        let value = fields.get(key).ok_or_else(|| format!("no {key}"))?;
        names
            .iter()
            .find(|&&name| name == value)
            .copied()
            .ok_or_else(|| format!("bad {key}={value}"))
    };
    let interval = fields.required("interval")?;
    let refresh = match fields.get("refresh") {
        Some("fixed") => Refresh::Fixed(interval),
        Some("variable") => Refresh::Variable(interval),
        other => return Err(format!("bad refresh {other:?}")),
    };
    let overload = match fields.get("overload") {
        None => false,
        Some("1") => true,
        Some(other) => return Err(format!("bad overload={other}")),
    };
    Ok(Some(Plan {
        target,
        class: named("class", &CLASSES)?,
        estimate: fields.number("estimate")?,
        start_reason: named("start_reason", &START_REASONS)?,
        start_offset: fields.number("start_offset")?,
        overload,
        refresh,
    }))
}

/// A line's GPU pass times (m3-plan Z3), if it has all four.
fn gpu_passes(fields: &Fields<'_>) -> Result<Option<GpuPasses>, String> {
    match fields.get("gpu") {
        None => {}
        Some("unknown" | "pending") => return Ok(None),
        Some(other) => return Err(format!("bad gpu={other}")),
    }
    let [upload, scene, backdrop, encode] =
        ["gpu_upload", "gpu_scene", "gpu_backdrop", "gpu_encode"].map(|key| fields.number(key));
    let [capture, snapshot, layer, mip_gen, post, tone_map] = [
        "gpu_capture",
        "gpu_snapshot",
        "gpu_layer",
        "gpu_mip_gen",
        "gpu_post",
        "gpu_tone_map",
    ]
    .map(|key| fields.number::<u64>(key));
    let others = [capture?, snapshot?, layer?, mip_gen?, post?, tone_map?];
    let [capture, snapshot, layer, mip_gen, post, tone_map] = others;
    match (upload?, scene?, backdrop?, encode?) {
        (None, None, None, None) if others.iter().all(Option::is_none) => Ok(None),
        (Some(upload), Some(scene), Some(backdrop), Some(encode)) => Ok(Some(GpuPasses {
            upload,
            scene,
            backdrop,
            encode,
            capture: capture.unwrap_or(0),
            snapshot: snapshot.unwrap_or(0),
            layer: layer.unwrap_or(0),
            mip_gen: mip_gen.unwrap_or(0),
            post: post.unwrap_or(0),
            tone_map: tone_map.unwrap_or(0),
        })),
        _ => Err("some of the GPU passes but not all".to_owned()),
    }
}

/// The `key=value` pairs of one line.
struct Fields<'a>(HashMap<&'a str, &'a str>);

impl<'a> Fields<'a> {
    fn of(line: &'a str) -> Result<Self, String> {
        line.split_whitespace()
            .map(|pair| {
                pair.split_once('=')
                    .ok_or_else(|| format!("{pair:?} is no key=value"))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    fn get(&self, key: &str) -> Option<&'a str> {
        self.0.get(key).copied()
    }

    fn number<T: FromStr>(&self, key: &str) -> Result<Option<T>, String> {
        self.get(key)
            .map(|value| value.parse().map_err(|_| format!("bad {key}={value}")))
            .transpose()
    }

    fn required<T: FromStr>(&self, key: &str) -> Result<T, String> {
        self.number(key)?.ok_or_else(|| format!("no {key}"))
    }

    /// A `0` or `1` field.
    fn flag(&self, key: &str) -> Result<Option<bool>, String> {
        match self.get(key) {
            None => Ok(None),
            Some("1") => Ok(Some(true)),
            Some("0") => Ok(Some(false)),
            Some(other) => Err(format!("bad {key}={other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Flip, FrameLine, GpuPasses, InFence, Outcome, Plan, Refresh, parse, parse_nested, parse_tty,
    };

    #[test]
    fn lines_parse_in_seq_order_and_unknown_fields_are_ignored() {
        let text = "\
seq=2 t_render=30 outcome=exhausted wakeups=2
seq=1 t_render=10 t_commit=11 t_frame_done=27 outcome=submitted slot=1 ack=3 \
work_at_done=1 in_flight=2 wakeups=1
seq=3 t_render=40 t_commit=40 outcome=bufferless ack=4 wakeups=0
";
        let lines = parse(text).unwrap();
        assert_eq!(
            lines[0],
            FrameLine {
                seq: 1,
                t_render: 10,
                t_commit: Some(11),
                t_frame_done: Some(27),
                outcome: Outcome::Submitted,
                ack: Some(3),
                work_at_done: Some(true),
                in_flight: Some(2),
                wakeups: 1,
            }
        );
        let seqs: Vec<u64> = lines.iter().map(|l| l.seq).collect();
        assert_eq!(seqs, [1, 2, 3]);
        assert_eq!(lines[2].outcome, Outcome::Bufferless);
        assert_eq!(lines[2].t_frame_done, None);
    }

    #[test]
    fn malformed_lines_are_errors() {
        for bad in [
            "seq=1 t_render=10 outcome=drawn wakeups=0",
            "seq=1 outcome=skipped wakeups=0",
            "seq=x t_render=10 outcome=skipped wakeups=0",
            "seq=1 t_render=10 outcome=skipped wakeups=0 stray",
            "seq=1 t_render=10 outcome=submitted work_at_done=2 wakeups=0",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    /// The nested lines as kokewm-core's `app::stats` tests write them: `host_commit` after
    /// `in_flight`, left out of an attempt that committed nothing.
    #[test]
    fn host_commits_are_read_from_the_nested_lines() {
        let text = "\
seq=1 t_render=10000000 t_commit=11000000 t_frame_done=26000000 outcome=submitted \
work_at_done=1 in_flight=1 host_commit=1 wakeups=0
seq=2 t_render=27000000 outcome=skipped wakeups=0
seq=3 t_render=28000000 t_commit=29000000 t_frame_done=43000000 outcome=bufferless \
work_at_done=0 host_commit=2 wakeups=0
seq=4 t_render=44000000 t_commit=45000000 outcome=submitted in_flight=1 \
host_commit=18446744073709551615 wakeups=0
";
        let lines = parse_nested(text).unwrap();
        let commits: Vec<(u64, Option<u64>)> =
            lines.iter().map(|l| (l.frame.seq, l.host_commit)).collect();
        assert_eq!(
            commits,
            [(1, Some(1)), (2, None), (3, Some(2)), (4, Some(u64::MAX))]
        );
        let frames: Vec<FrameLine> = lines.into_iter().map(|l| l.frame).collect();
        assert_eq!(
            frames,
            parse(text).unwrap(),
            "the frame fields read as ever"
        );
        for bad in ["host_commit=", "host_commit=x", "host_commit=-1"] {
            let text = format!("seq=1 t_render=10 t_commit=11 outcome=submitted {bad} wakeups=0");
            assert!(parse_nested(&text).is_err(), "{text}");
        }
    }

    /// Z3: a TTY line's first damage, and its GPU pass times (each, and together for Z14's
    /// table); unknown or pending times are none, and a line with some of the passes only is malformed.
    #[test]
    fn tty_lines_carry_the_damage_and_the_gpu_time() {
        let lines = parse_tty(
            "seq=1 t_render=10 t_damage=7 outcome=submitted gpu_upload=1 gpu_scene=20 \
gpu_backdrop=300 gpu_encode=4000 wakeups=0
seq=2 t_render=30 outcome=submitted gpu=unknown wakeups=0
seq=3 t_render=50 outcome=submitted gpu=pending wakeups=0
",
        )
        .unwrap();
        let fields: Vec<(Option<u64>, Option<GpuPasses>)> = lines
            .iter()
            .map(|l| (l.flip.t_damage, l.flip.gpu))
            .collect();
        let passes = GpuPasses {
            upload: 1,
            scene: 20,
            backdrop: 300,
            encode: 4000,
            ..GpuPasses::default()
        };
        assert_eq!(
            fields,
            [(Some(7), Some(passes)), (None, None), (None, None)]
        );
        assert_eq!(passes.total(), 4321);
        for bad in [
            "seq=1 t_render=10 outcome=submitted gpu_scene=20 wakeups=0",
            "seq=1 t_render=10 outcome=submitted gpu_post=20 wakeups=0",
            "seq=1 t_render=10 outcome=submitted gpu=maybe wakeups=0",
            "seq=1 t_render=10 outcome=submitted gpu_upload=1 gpu_scene=x gpu_backdrop=3 \
             gpu_encode=4 wakeups=0",
        ] {
            assert!(parse_tty(bad).is_err(), "{bad}");
        }
    }

    /// M5a T1: a TTY line's capture pass (C2) and M4's offscreen passes, each written only
    /// when the frame recorded it, count in its GPU time, as do M5b's tone-mapped captures
    /// (m5b-plan E3); the color paths (`gpu_color=`) are no time.
    #[test]
    fn tty_lines_carry_the_capture_and_offscreen_passes() {
        let lines = parse_tty(
            "seq=1 t_render=10 outcome=submitted gpu_upload=1 gpu_scene=20 gpu_backdrop=300 \
gpu_encode=4000 gpu_capture=50000 gpu_snapshot=600000 gpu_mip_gen=0 gpu_post=7000000 \
gpu_tone_map=80000000 gpu_color=decode+yuv wakeups=0
",
        )
        .unwrap();
        let passes = lines[0].flip.gpu.unwrap();
        assert_eq!(
            passes,
            GpuPasses {
                upload: 1,
                scene: 20,
                backdrop: 300,
                encode: 4000,
                capture: 50_000,
                snapshot: 600_000,
                layer: 0,
                mip_gen: 0,
                post: 7_000_000,
                tone_map: 80_000_000,
            }
        );
        assert_eq!(passes.total(), 87_654_321);
    }

    /// M5a T3 (m5a-plan 3 の 20): a planned frame's line, as kokewm-core's `app::stats` tests
    /// write it, tells its plan; a line without `target=` has none, and a target without
    /// its class, reason or refresh, or with names unknown, is malformed.
    #[test]
    fn tty_lines_carry_the_plan_of_their_start() {
        let lines = parse_tty(
            "seq=1 t_render=14000000 t_commit=15000000 t_frame_done=20000000 \
outcome=submitted work_at_done=1 in_flight=1 vblank_seq=3 in_fence=pending \
gpu_done=1 target=20000000 class=composite estimate=6000000 start_reason=planned \
start_offset=5000000 refresh=fixed interval=6944444 wakeups=0
seq=2 t_render=50000000 t_commit=51000000 t_frame_done=66000000 \
outcome=submitted work_at_done=1 in_flight=1 vblank_seq=4 in_fence=pending \
gpu_done=1 target=300000000 class=scanout start_reason=no-headroom overload=1 \
refresh=variable interval=6944444 wakeups=0
seq=3 t_render=67000000 outcome=skipped wakeups=0
",
        )
        .unwrap();
        let plans: Vec<Option<Plan>> = lines.iter().map(|l| l.flip.plan).collect();
        assert_eq!(
            plans,
            [
                Some(Plan {
                    target: 20_000_000,
                    class: "composite",
                    estimate: Some(6_000_000),
                    start_reason: "planned",
                    start_offset: Some(5_000_000),
                    overload: false,
                    refresh: Refresh::Fixed(6_944_444),
                }),
                Some(Plan {
                    target: 300_000_000,
                    class: "scanout",
                    estimate: None,
                    start_reason: "no-headroom",
                    start_offset: None,
                    overload: true,
                    refresh: Refresh::Variable(6_944_444),
                }),
                None,
            ]
        );
        assert_eq!(plans[0].unwrap().vrr_miss_after(), None);
        assert_eq!(plans[1].unwrap().vrr_miss_after(), Some(306_944_444));
        let line = "seq=1 t_render=10 outcome=submitted wakeups=0";
        let plan = "target=20 class=composite start_reason=cold refresh=fixed interval=7";
        assert!(parse_tty(&format!("{line} {plan}")).is_ok());
        for bad in [
            plan.replace("class=composite ", ""),
            plan.replace("class=composite", "class=overlay"),
            plan.replace("start_reason=cold", "start_reason=late"),
            plan.replace(" start_reason=cold", ""),
            plan.replace("refresh=fixed", "refresh=vrr"),
            plan.replace(" interval=7", ""),
            format!("{plan} overload=0"),
            plan.replace("target=20", "target=x"),
        ] {
            let text = format!("{line} {bad}");
            assert!(parse_tty(&text).is_err(), "{text}");
        }
    }

    /// A TTY line tells when the earliest client commit it shows first was made
    /// (`t_client_commit=`) and when the earliest input it shows first came (`t_input=`;
    /// m5a-plan T2, 2.1 の 8), and how long a commit it shows first was held for its fence
    /// (`client_fence_wait=`; m5b-plan E3), each left out while unknown.
    #[test]
    fn tty_lines_carry_the_client_commit_and_the_input() {
        let text = "\
output=DP-2 seq=1 t_render=10 t_commit=12 t_frame_done=20 outcome=submitted t_client_commit=5 \
t_input=3 client_fence_wait=2 wakeups=0
output=DP-2 seq=2 t_render=30 t_commit=32 t_frame_done=40 outcome=submitted wakeups=0
";
        let lines = parse_tty(text).unwrap();
        assert_eq!(
            lines
                .iter()
                .map(|l| (
                    l.flip.t_client_commit,
                    l.flip.t_input,
                    l.flip.client_fence_wait
                ))
                .collect::<Vec<_>>(),
            [(Some(5), Some(3), Some(2)), (None, None, None)]
        );
        assert!(
            parse_tty("seq=1 t_render=1 outcome=submitted t_client_commit=x wakeups=0").is_err()
        );
    }

    /// A line tells when kokeWM saw the GPU complete the frame (`t_gpu_done=`; J-2201), left
    /// out while not seen.
    #[test]
    fn tty_lines_carry_when_the_gpu_was_seen_done() {
        let text = "\
output=HEADLESS-1 seq=1 t_render=10 t_commit=12 t_frame_done=20 t_gpu_done=15 \
outcome=submitted wakeups=0
output=HEADLESS-1 seq=2 t_render=30 t_commit=32 t_frame_done=40 outcome=submitted wakeups=0
";
        let lines = parse_tty(text).unwrap();
        assert_eq!(
            lines.iter().map(|l| l.flip.t_gpu_done).collect::<Vec<_>>(),
            [Some(15), None]
        );
        assert!(parse_tty("seq=1 t_render=1 outcome=submitted t_gpu_done=x wakeups=0").is_err());
    }

    /// The TTY lines as kokewm-core's `app::stats` tests write them: the flip's fields after
    /// `in_flight`, each left out while unknown, `modeset` only when true.
    #[test]
    fn tty_lines_carry_the_flip_fields() {
        let text = "\
seq=1 t_render=10000000 t_commit=11000000 t_frame_done=80000000 outcome=submitted \
work_at_done=1 in_flight=1 vblank_seq=1 in_fence=pending modeset=1 gpu_done=1 wakeups=0
seq=2 t_render=1000000000 t_commit=1002000000 t_frame_done=1016000000 outcome=submitted \
work_at_done=1 in_flight=1 vblank_seq=123456 in_fence=signaled gpu_done=0 wakeups=3
seq=3 t_render=1000000000 t_commit=1002000000 t_frame_done=1016000000 outcome=submitted \
work_at_done=1 in_flight=1 vblank_seq=4294967295 in_fence=implicit gpu_done=0 wakeups=3
seq=4 t_render=1000000000 t_commit=1002000000 outcome=submitted in_flight=1 \
in_fence=pending wakeups=3
seq=5 t_render=1020000000 outcome=skipped wakeups=1
";
        let lines = parse_tty(text).unwrap();
        let flips: Vec<Flip> = lines.iter().map(|l| l.flip).collect();
        assert_eq!(
            flips,
            [
                Flip {
                    vblank_seq: Some(1),
                    in_fence: Some(InFence::Pending),
                    modeset: true,
                    gpu_done: Some(true),
                    t_damage: None,
                    gpu: None,
                    plan: None,
                    t_client_commit: None,
                    t_input: None,
                    t_gpu_done: None,
                    client_fence_wait: None,
                },
                Flip {
                    vblank_seq: Some(123_456),
                    in_fence: Some(InFence::Signaled),
                    modeset: false,
                    gpu_done: Some(false),
                    t_damage: None,
                    gpu: None,
                    plan: None,
                    t_client_commit: None,
                    t_input: None,
                    t_gpu_done: None,
                    client_fence_wait: None,
                },
                Flip {
                    vblank_seq: Some(u32::MAX),
                    in_fence: Some(InFence::Implicit),
                    modeset: false,
                    gpu_done: Some(false),
                    t_damage: None,
                    gpu: None,
                    plan: None,
                    t_client_commit: None,
                    t_input: None,
                    t_gpu_done: None,
                    client_fence_wait: None,
                },
                Flip {
                    in_fence: Some(InFence::Pending),
                    ..Flip::default()
                },
                Flip::default(),
            ]
        );
        assert_eq!(
            lines[0].frame,
            FrameLine {
                seq: 1,
                t_render: 10_000_000,
                t_commit: Some(11_000_000),
                t_frame_done: Some(80_000_000),
                outcome: Outcome::Submitted,
                ack: None,
                work_at_done: Some(true),
                in_flight: Some(1),
                wakeups: 0,
            }
        );
        assert_eq!(lines[4].frame.outcome, Outcome::Skipped);
        let nested: Vec<FrameLine> = parse(text).unwrap();
        let frames: Vec<FrameLine> = lines.into_iter().map(|l| l.frame).collect();
        assert_eq!(nested, frames, "the nested reading ignores the TTY fields");
    }

    /// The TTY's heads write one file, each line naming its head's output (M2 B4) and each
    /// head counting its own `seq`; M1's lines name none.
    #[test]
    fn tty_lines_name_their_output() {
        let text = "\
output=HDMI-A-2 seq=1 t_render=10 t_commit=11 outcome=submitted in_flight=1 modeset=1 wakeups=0
output=DP-2 seq=1 t_render=12 t_commit=13 outcome=submitted in_flight=1 modeset=1 wakeups=0
output=HDMI-A-2 seq=2 t_render=20 outcome=skipped wakeups=1
seq=7 t_render=30 outcome=skipped wakeups=1
";
        let lines = parse_tty(text).unwrap();
        let named: Vec<(Option<&str>, u64)> = lines
            .iter()
            .map(|l| (l.output.as_deref(), l.frame.seq))
            .collect();
        assert_eq!(
            named,
            [
                (Some("HDMI-A-2"), 1),
                (Some("DP-2"), 1),
                (Some("HDMI-A-2"), 2),
                (None, 7)
            ]
        );
        assert!(parse_tty("output= seq=1 t_render=1 outcome=skipped wakeups=0").is_err());
    }

    /// A head driven again after its monitor went and came (O4) writes its lines anew from
    /// `seq=1`, in the file after its earlier ones: they are another instance of the head,
    /// each in its own `seq` order.
    #[test]
    fn a_head_driven_again_counts_its_lines_anew() {
        let text = "\
output=DP-4 seq=1 t_render=10 outcome=skipped wakeups=0
output=DP-4 seq=2 t_render=20 outcome=skipped wakeups=0
output=DP-2 seq=1 t_render=30 outcome=skipped wakeups=0
output=DP-4 seq=1 t_render=40 outcome=skipped wakeups=0
output=DP-2 seq=2 t_render=50 outcome=skipped wakeups=0
output=DP-4 seq=2 t_render=60 outcome=skipped wakeups=0
";
        let lines = parse_tty(text).unwrap();
        let named: Vec<(Option<&str>, usize, u64, u64)> = lines
            .iter()
            .map(|l| {
                (
                    l.output.as_deref(),
                    l.instance,
                    l.frame.seq,
                    l.frame.t_render,
                )
            })
            .collect();
        assert_eq!(
            named,
            [
                (Some("DP-4"), 0, 1, 10),
                (Some("DP-2"), 0, 1, 30),
                (Some("DP-4"), 0, 2, 20),
                (Some("DP-2"), 0, 2, 50),
                (Some("DP-4"), 1, 1, 40),
                (Some("DP-4"), 1, 2, 60),
            ]
        );
    }

    #[test]
    fn malformed_tty_fields_are_errors() {
        let line = "seq=1 t_render=10 t_commit=11 outcome=submitted wakeups=0";
        for bad in [
            "in_fence=late",
            "in_fence=",
            "modeset=0",
            "modeset=true",
            "gpu_done=2",
            "vblank_seq=-1",
            "vblank_seq=4294967296",
        ] {
            let text = format!("{line} {bad}");
            assert!(parse_tty(&text).is_err(), "{text}");
        }
        assert!(parse_tty("seq=1 outcome=skipped wakeups=0").is_err());
        assert!(parse_tty(line).is_ok());
    }
}
