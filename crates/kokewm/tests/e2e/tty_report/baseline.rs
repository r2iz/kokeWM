// SPDX-License-Identifier: GPL-3.0-or-later
//! The baseline of a TTY run's frames (m3-plan Z14): each head's missed vblanks by cause
//! (3 の 52; [`misses`]) and the GPU time of its frames' passes (Z3), as the two tables S7a's
//! s7a-baseline is read by (m3-plan 7.1). kokeWM's misses (its CPU's and its GPU's) on all
//! heads together are the number m3-plan 2.4 holds to 0: Z15 fixes any. The late-commits
//! are counted, not held to anything. A third table gives each head's latency to the flip
//! (M5a T3; m5a-plan 2.1 の 8): commit to shown, and target to shown of the frames whose
//! start was planned, with the reasons of their starts.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use super::flips::{self, Flips, Modesets};
use super::misses::{self, MissCauses};
use super::session::Resume;
use crate::stats_log::{self, GpuPasses, Outcome, START_REASONS, TtyFrameLine};

/// What the times table is.
pub(crate) const TIMES_TABLE: &str = "the frames' times, ms (p50/p99; m3-plan Z3, Z14): kokeWM's \
                                      CPU from render to commit (shm copies included), its GPU \
                                      passes";

/// What the latency table is.
pub(crate) const SHOWN_TABLE: &str = "the frames' latency to their flip, ms (p50/p95/p99; \
                                      m5a-plan 2.1 の 8, 3 の 20): commit to shown of the \
                                      frames that are no modeset, and target to shown of the \
                                      planned frames (negative: seen before the target)";

/// A head's flips and the causes of its misses, over each time it was driven: a head driven
/// again after its monitor went and came counts its frames anew, each time on its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeadFlips {
    pub(crate) flips: Flips,
    pub(crate) causes: MissCauses,
    /// How many times the head was driven.
    pub(crate) driven: usize,
}

/// The flips of a head's `lines` (in `seq` order), its first time driven resumed as
/// `resumes` says, whose modesets come as `modesets` says.
pub(crate) fn head_flips(
    lines: &[TtyFrameLine],
    resumes: &[Resume],
    modesets: Modesets,
) -> HeadFlips {
    let mut instances = lines.chunk_by(|a, b| a.instance == b.instance);
    let first = instances.next().unwrap_or_default();
    let flips = flips::flips(first, resumes, modesets);
    let mut head = HeadFlips {
        causes: misses::causes(first, &flips.missed),
        flips,
        driven: 1,
    };
    for instance in instances {
        let other = flips::flips(instance, &[], modesets);
        head.causes.absorb(misses::causes(instance, &other.missed));
        head.flips.absorb(other);
        head.driven += 1;
    }
    head
}

/// The frames of `lines` rendered within `span` of the last one's render (by `t_render`).
pub(crate) fn last(lines: &[TtyFrameLine], span: Duration) -> Vec<TtyFrameLine> {
    let Some(end) = lines.iter().map(|l| l.frame.t_render).max() else {
        return Vec::new();
    };
    let from = end.saturating_sub(u64::try_from(span.as_nanos()).unwrap_or(u64::MAX));
    lines
        .iter()
        .filter(|l| l.frame.t_render >= from)
        .cloned()
        .collect()
}

/// One head's row of both tables.
#[derive(Clone, Debug)]
struct HeadRow {
    head: String,
    due: usize,
    missed: usize,
    late_commit: usize,
    cpu: usize,
    gpu: usize,
    window_unknown: usize,
    by_estimate: usize,
    submitted: usize,
    /// The CPU's time from render to commit of its submitted frames, in ns.
    render_to_commit: Vec<u64>,
    /// The GPU times of its submitted frames that have them.
    passes: Vec<GpuPasses>,
    /// From the commit to the flip of its submitted frames that are no modeset, in ns.
    commit_to_shown: Vec<u64>,
    /// From the target to the flip of its planned frames, in ns.
    target_to_shown: Vec<i64>,
    /// Its planned frames by the reason of their start, in [`START_REASONS`]' order.
    reasons: [usize; START_REASONS.len()],
}

/// The baseline tables of a run's heads, in the order they were added.
#[derive(Clone, Debug, Default)]
pub(crate) struct Baseline {
    rows: Vec<HeadRow>,
}

impl Baseline {
    /// Adds the head `head` (none for a run whose one head names no output): its frame
    /// `lines` and their flips `f`.
    pub(crate) fn add(&mut self, head: Option<&str>, lines: &[TtyFrameLine], f: &HeadFlips) {
        let submitted = lines
            .iter()
            .filter(|l| l.frame.outcome == Outcome::Submitted);
        self.rows.push(HeadRow {
            head: head.unwrap_or("the head").to_owned(),
            due: f.flips.due.len(),
            missed: f.flips.missed.len(),
            late_commit: f.causes.late_commit.len(),
            cpu: f.causes.compositor_cpu.len(),
            gpu: f.causes.compositor_gpu.len(),
            window_unknown: f.causes.window_unknown.len(),
            by_estimate: f.causes.by_estimate.len(),
            submitted: submitted.clone().count(),
            render_to_commit: submitted
                .clone()
                .filter_map(|l| l.frame.t_commit?.checked_sub(l.frame.t_render))
                .collect(),
            passes: submitted.clone().filter_map(|l| l.flip.gpu).collect(),
            commit_to_shown: submitted
                .clone()
                .filter(|l| !l.flip.modeset)
                .filter_map(|l| l.frame.t_frame_done?.checked_sub(l.frame.t_commit?))
                .collect(),
            target_to_shown: submitted
                .clone()
                .filter_map(|l| {
                    let shown = i64::try_from(l.frame.t_frame_done?).ok()?;
                    Some(shown - i64::try_from(l.flip.plan?.target).ok()?)
                })
                .collect(),
            reasons: START_REASONS.map(|reason| {
                submitted
                    .clone()
                    .filter(|l| l.flip.plan.is_some_and(|p| p.start_reason == reason))
                    .count()
            }),
        });
    }

    /// The baseline of a stats file alone, such as a headless run's (m3-plan Z14), which has
    /// no log: no resumes, each head's first frame its only modeset.
    pub(crate) fn of_stats(text: &str) -> Result<Self, String> {
        let mut heads: BTreeMap<Option<String>, Vec<TtyFrameLine>> = BTreeMap::new();
        for line in stats_log::parse_tty(text)? {
            heads.entry(line.output.clone()).or_default().push(line);
        }
        let mut baseline = Self::default();
        for (head, lines) in &heads {
            let f = head_flips(lines, &[], Modesets::AtResumes);
            baseline.add(head.as_deref(), lines, &f);
        }
        Ok(baseline)
    }

    /// kokeWM's missed vblanks on all heads: its CPU's and its GPU's.
    pub(crate) fn compositor_misses(&self) -> usize {
        self.rows.iter().map(|r| r.cpu + r.gpu).sum()
    }

    /// The due flips of the head `head` and the misses of kokeWM's GPU among them (both 0 for
    /// a head without frames).
    pub(crate) fn gpu_misses_of(&self, head: &str) -> (usize, usize) {
        self.rows
            .iter()
            .filter(|r| r.head == head)
            .fold((0, 0), |(due, gpu), r| (due + r.due, gpu + r.gpu))
    }

    /// The due flips on all heads.
    pub(crate) fn due_flips(&self) -> usize {
        self.rows.iter().map(|r| r.due).sum()
    }

    /// The missed vblanks on all heads that the split cannot tell apart: those without a
    /// cause (no flip before, or no times), and those whose GPU window had no time (it
    /// counted as zero).
    pub(crate) fn uncertain_misses(&self) -> (usize, usize) {
        let all = self.all();
        let classified = all.late_commit + all.cpu + all.gpu;
        (all.missed.saturating_sub(classified), all.window_unknown)
    }

    /// The line that sums the table up.
    pub(crate) fn summary(&self) -> String {
        let all = self.all();
        format!(
            "missed vblanks on all heads (m3-plan Z14, 3 の 52): kokeWM's {} (CPU {}, GPU {}), \
             late-commit {}, of {} due flips; S7a's s7a-baseline needs kokeWM's at 0 (else Z15, \
             m3-plan 2.4)",
            all.cpu + all.gpu,
            all.cpu,
            all.gpu,
            all.late_commit,
            all.due
        )
    }

    /// The table of each head's missed vblanks by cause, and all heads together.
    pub(crate) fn misses_table(&self) -> Vec<String> {
        let header = [
            "head",
            "due flips",
            "missed",
            "late-commit",
            "kokeWM CPU",
            "kokeWM GPU",
            "unclassified",
            "no GPU window",
            "by estimate",
        ];
        let row = |r: &HeadRow| {
            let classified = r.late_commit + r.cpu + r.gpu;
            let counts = [
                r.due,
                r.missed,
                r.late_commit,
                r.cpu,
                r.gpu,
                r.missed.saturating_sub(classified),
                r.window_unknown,
                r.by_estimate,
            ];
            std::iter::once(r.head.clone())
                .chain(counts.map(|n| n.to_string()))
                .collect()
        };
        let mut rows: Vec<Vec<String>> = vec![header.map(str::to_owned).to_vec()];
        rows.extend(self.rows.iter().map(row));
        rows.push(row(&self.all()));
        aligned(&rows)
    }

    /// The table of each head's frame times: p50 and p99 of the CPU's render to commit, of
    /// each GPU pass and of the frame's GPU time, and the largest of that, in ms.
    pub(crate) fn times_table(&self) -> Vec<String> {
        let header = [
            "head",
            "timed",
            "render-commit",
            "upload",
            "scene",
            "backdrop",
            "encode",
            "frame",
            "frame max",
        ];
        let mut rows: Vec<Vec<String>> = vec![header.map(str::to_owned).to_vec()];
        for r in &self.rows {
            let pass =
                |of: fn(&GpuPasses) -> u64| -> Vec<u64> { r.passes.iter().map(of).collect() };
            let frame = pass(|p| p.total());
            let mut row = vec![
                r.head.clone(),
                format!("{}/{}", r.passes.len(), r.submitted),
                p50_p99(r.render_to_commit.clone()),
            ];
            for times in [
                pass(|p| p.upload),
                pass(|p| p.scene),
                pass(|p| p.backdrop),
                pass(|p| p.encode),
                frame.clone(),
            ] {
                row.push(p50_p99(times));
            }
            row.push(
                frame
                    .iter()
                    .max()
                    .map_or_else(|| "-".to_owned(), |&ns| ms(ns)),
            );
            rows.push(row);
        }
        aligned(&rows)
    }
}

impl Baseline {
    /// The table of each head's latency to the flip: how many frames each part counts, and
    /// their p50, p95 and p99 in ms (`-` without any).
    pub(crate) fn shown_table(&self) -> Vec<String> {
        let header = [
            "head",
            "shown",
            "commit-shown p50/p95/p99",
            "planned",
            "target-shown p50/p95/p99",
        ];
        let mut rows: Vec<Vec<String>> = vec![header.map(str::to_owned).to_vec()];
        for r in &self.rows {
            let commit: Vec<i64> = r
                .commit_to_shown
                .iter()
                .map(|&ns| i64::try_from(ns).unwrap_or(i64::MAX))
                .collect();
            rows.push(vec![
                r.head.clone(),
                r.commit_to_shown.len().to_string(),
                p50_p95_p99(commit),
                r.target_to_shown.len().to_string(),
                p50_p95_p99(r.target_to_shown.clone()),
            ]);
        }
        aligned(&rows)
    }

    /// Each head's planned frames by the reason of their start (`DP-2: planned 452,
    /// not-later 30`); none for a head without a planned frame.
    pub(crate) fn start_reasons(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|r| r.reasons.iter().any(|&n| n > 0))
            .map(|r| {
                let counted: Vec<String> = START_REASONS
                    .iter()
                    .zip(r.reasons)
                    .filter(|&(_, n)| n > 0)
                    .map(|(reason, n)| format!("{reason} {n}"))
                    .collect();
                format!("{}: {}", r.head, counted.join(", "))
            })
            .collect()
    }

    /// All heads together, as one row.
    fn all(&self) -> HeadRow {
        let mut all = HeadRow {
            head: "all".to_owned(),
            due: 0,
            missed: 0,
            late_commit: 0,
            cpu: 0,
            gpu: 0,
            window_unknown: 0,
            by_estimate: 0,
            submitted: 0,
            render_to_commit: Vec::new(),
            passes: Vec::new(),
            commit_to_shown: Vec::new(),
            target_to_shown: Vec::new(),
            reasons: [0; START_REASONS.len()],
        };
        for r in &self.rows {
            all.due += r.due;
            all.missed += r.missed;
            all.late_commit += r.late_commit;
            all.cpu += r.cpu;
            all.gpu += r.gpu;
            all.window_unknown += r.window_unknown;
            all.by_estimate += r.by_estimate;
        }
        all
    }
}

/// `ns` in milliseconds, to the microsecond.
fn ms(ns: u64) -> String {
    format!("{:.3}", ns as f64 / 1e6)
}

/// The 50th and 99th percentiles of `times` in ms, `p50/p99` (each the rank p % of the way
/// from the first to the last, rounded); `-` without any.
fn p50_p99(mut times: Vec<u64>) -> String {
    times.sort_unstable();
    let Some(last) = times.len().checked_sub(1) else {
        return "-".to_owned();
    };
    let at = |p: usize| ms(times[(p * last + 50) / 100]);
    format!("{}/{}", at(50), at(99))
}

/// The 50th, 95th and 99th percentiles of `times` (ns, signed) in ms, `p50/p95/p99`, ranked
/// as [`p50_p99`]; `-` without any.
fn p50_p95_p99(mut times: Vec<i64>) -> String {
    times.sort_unstable();
    let Some(last) = times.len().checked_sub(1) else {
        return "-".to_owned();
    };
    let at = |p: usize| format!("{:.3}", times[(p * last + 50) / 100] as f64 / 1e6);
    format!("{}/{}/{}", at(50), at(95), at(99))
}

/// `rows` as lines of columns two spaces apart: the first column left-aligned, the others
/// right-aligned, each as wide as its widest cell.
fn aligned(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    rows.iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .zip(&widths)
                .enumerate()
                .map(|(c, (cell, &w))| {
                    if c == 0 {
                        format!("{cell:<w$}")
                    } else {
                        format!("{cell:>w$}")
                    }
                })
                .collect();
            cells.join("  ")
        })
        .collect()
}

impl fmt::Display for Baseline {
    /// The summary, then both tables.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.summary())?;
        for line in self.misses_table() {
            writeln!(f, "  {line}")?;
        }
        writeln!(f, "{TIMES_TABLE}")?;
        for line in self.times_table() {
            writeln!(f, "  {line}")?;
        }
        writeln!(f, "{SHOWN_TABLE}")?;
        for line in self.shown_table().into_iter().chain(self.start_reasons()) {
            writeln!(f, "  {line}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Baseline, HeadRow};
    use crate::artifacts::Artifacts;
    use crate::tty_report::misses::{MARGIN_NS, WINDOW};
    use crate::tty_run_script;

    /// A flipped frame line of `output`: frame `seq` flipped at vblank `vblank` at `flip` ms,
    /// rendered at `render`, committed at `commit`, its damage at `damage` (ms), with
    /// `scene_us` µs of scene pass (and 10, 30 and 100 µs of upload, backdrop and encode).
    fn line(
        output: &str,
        seq: u64,
        vblank: u32,
        [flip, render, commit, damage]: [f64; 4],
        scene_us: u64,
    ) -> String {
        let ns = |ms: f64| (ms * 1e6) as u64;
        let modeset = if seq == 1 { " modeset=1" } else { "" };
        format!(
            "seq={seq} t_render={} t_commit={} t_frame_done={} t_damage={} outcome=submitted \
             work_at_done=1 in_flight=1 vblank_seq={vblank} in_fence=pending{modeset} gpu_done=1 \
             gpu_upload=10000 gpu_scene={} gpu_backdrop=30000 gpu_encode=100000 wakeups=1 \
             output={output}\n",
            ns(render),
            ns(commit),
            ns(flip),
            ns(damage),
            scene_us * 1000,
        )
    }

    /// Frame `seq` of `output` flipped at vblank `base + seq`, 16 ms apart from 1000 ms:
    /// damaged 11 ms, rendered 10 ms and committed 9 ms before its flip, with 2 ms of scene.
    fn on_time(output: &str, base: u32, seq: u64) -> String {
        let flip = 1000.0 + 16.0 * seq as f64;
        line(
            output,
            seq,
            base + seq as u32,
            [flip, flip - 10.0, flip - 9.0, flip - 11.0],
            2000,
        )
    }

    /// DP-2: frames 1–5 on time, 6 late-commit (its damage 1 ms before the due vblank, within
    /// the 2.14 ms GPU window and the 1 ms margin), 7 the GPU's (damage, render and commit in
    /// time); HDMI-A-1: frames 1–3 on time, 4 the CPU's (its commit 1 ms after the due
    /// vblank). Each missed frame flips two vblanks after the one before.
    fn two_heads() -> String {
        let mut text = String::new();
        for seq in 1..=5 {
            text += &on_time("DP-2", 100, seq);
        }
        text += &line("DP-2", 6, 107, [1112.0, 1095.5, 1096.0, 1095.0], 2000);
        text += &line("DP-2", 7, 109, [1144.0, 1114.0, 1115.0, 1113.0], 2000);
        for seq in 1..=3 {
            text += &on_time("HDMI-A-1", 200, seq);
        }
        text += &line("HDMI-A-1", 4, 205, [1080.0, 1051.0, 1065.0, 1050.0], 2000);
        text
    }

    /// m3-plan Z14: each head's due flips and misses by cause, and all heads together; kokeWM's
    /// misses are its CPU's and its GPU's.
    #[test]
    fn the_table_counts_each_heads_misses_by_cause_and_all_heads_together() {
        let b = Baseline::of_stats(&two_heads()).unwrap();
        assert_eq!(b.compositor_misses(), 2);
        assert_eq!(
            b.misses_table(),
            [
                "head      due flips  missed  late-commit  kokeWM CPU  kokeWM GPU  unclassified  no GPU window  by estimate",
                "DP-2              6       2            1           0           1             0              0            0",
                "HDMI-A-1          3       1            0           1           0             0              0            0",
                "all               9       3            1           1           1             0              0            0",
            ]
        );
        assert_eq!(
            b.summary(),
            "missed vblanks on all heads (m3-plan Z14, 3 の 52): kokeWM's 2 (CPU 1, GPU 1), \
             late-commit 1, of 9 due flips; S7a's s7a-baseline needs kokeWM's at 0 (else Z15, \
             m3-plan 2.4)"
        );
    }

    /// The times table gives the CPU's render to commit, each GPU pass and the frame's GPU
    /// time at p50 and p99 (the rounded rank), and the frame's largest, over the frames that
    /// have them.
    #[test]
    fn the_times_table_gives_the_cpu_and_each_pass_at_p50_and_p99() {
        let mut text = String::new();
        for seq in 1..=100 {
            let flip = 1000.0 + 16.0 * seq as f64;
            text += &line(
                "DP-2",
                seq,
                100 + seq as u32,
                [flip, flip - 10.0, flip - 9.0, flip - 11.0],
                seq * 10,
            );
        }
        text += "seq=101 t_render=2700000000 outcome=submitted gpu=unknown wakeups=1 \
                 output=DP-2\n";
        let b = Baseline::of_stats(&text).unwrap();
        assert_eq!(
            b.times_table(),
            [
                "head    timed  render-commit       upload        scene     backdrop       encode        frame  frame max",
                "DP-2  100/101    1.000/1.000  0.010/0.010  0.510/0.990  0.030/0.030  0.100/0.100  0.650/1.130      1.140",
            ]
        );
    }

    /// `tty-run.sh`'s summary splits each head's missed vblanks as this report does (m3-plan
    /// 3 の 52, the [`misses`](super::misses) module), with the same window and margin: the
    /// same stats give the same late-commits, kokeWM's CPU and GPU misses, unclassified misses
    /// and misses without a GPU time in their window, per head and on all heads. The stats:
    /// [`two_heads`] as it is, without HDMI-A-1's GPU times (its miss has no window, and its
    /// commit 1 ms after the due vblank stays the CPU's), and without the damage lines (each
    /// frame's render start stands for its damage, which moves no miss here), and with DP-2's
    /// frame 3 taking 15 ms of GPU time (its window makes frame 7's damage too late).
    #[test]
    fn the_scripts_summary_splits_the_misses_as_the_report_does() {
        let artifacts = Artifacts::new("tty_run_summary_misses_by_cause");
        assert_eq!(
            [
                tty_run_script::script_value("MISS_WINDOW"),
                tty_run_script::script_value("MISS_MARGIN_NS"),
            ],
            [WINDOW.to_string(), MARGIN_NS.to_string()]
        );
        let without_gpu_times: String = two_heads()
            .lines()
            .map(|l| {
                if l.ends_with("output=HDMI-A-1") {
                    l.split(' ')
                        .filter(|f| !f.starts_with("gpu_") || f.starts_with("gpu_done"))
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    l.to_owned()
                }
            })
            .map(|l| l + "\n")
            .collect();
        let without_damage: String = two_heads()
            .lines()
            .map(|l| {
                l.split(' ')
                    .filter(|f| !f.starts_with("t_damage="))
                    .collect::<Vec<_>>()
                    .join(" ")
                    + "\n"
            })
            .collect();
        let slow_frame_3: String = two_heads()
            .lines()
            .map(|l| {
                if l.starts_with("seq=3 ") && l.ends_with("output=DP-2") {
                    l.replace("gpu_scene=2000000", "gpu_scene=15000000") + "\n"
                } else {
                    format!("{l}\n")
                }
            })
            .collect();
        let estimated_frame_7 = plan_dp2(
            7,
            "target=1128000000 class=composite estimate=16000000 \
             start_reason=planned start_offset=0 refresh=fixed interval=16000000",
        );
        let vrr_frames_6_and_7 = plan_dp2(
            6,
            "target=1106000000 class=composite start_reason=vrr refresh=variable \
             interval=7000000",
        );
        let vrr_frames_6_and_7 = plan_lines(
            &vrr_frames_6_and_7,
            7,
            "target=1125000000 class=composite start_reason=vrr refresh=variable \
             interval=7000000",
        );
        let cases = [
            two_heads(),
            without_gpu_times,
            without_damage,
            slow_frame_3,
            estimated_frame_7,
            vrr_frames_6_and_7,
        ];
        let all = cases.clone().map(|s| Baseline::of_stats(&s).unwrap().all());
        let counts = |r: &HeadRow| (r.late_commit, r.cpu, r.gpu, r.window_unknown);
        assert_eq!(counts(&all[0]), (1, 1, 1, 0));
        assert_eq!(counts(&all[1]), (1, 1, 1, 1));
        assert_eq!(counts(&all[2]), (1, 1, 1, 0));
        assert_eq!(counts(&all[3]), (2, 1, 0, 0), "a wider window makes 7 late");
        assert_eq!(
            counts(&all[4]),
            (2, 1, 0, 0),
            "an estimate of 16 ms makes 7's damage at 1113 ms late for 1128 ms"
        );
        assert_eq!(all[4].by_estimate, 1);
        assert_eq!(
            (all[5].missed, counts(&all[5])),
            (2, (0, 1, 1, 0)),
            "under VRR 6 is seen in time for its target, 7 is the GPU's from its target"
        );
        for (n, stats) in cases.iter().enumerate() {
            let b = Baseline::of_stats(stats).unwrap();
            let split = |r: &HeadRow| {
                format!(
                    "late-commit {}, kokeWM's CPU {}, kokeWM's GPU {}; unclassified {}; no GPU \
                     time in the window {}",
                    r.late_commit,
                    r.cpu,
                    r.gpu,
                    r.missed - r.late_commit - r.cpu - r.gpu,
                    r.window_unknown
                )
            };
            let mut expected: Vec<String> = b
                .rows
                .iter()
                .filter(|r| r.missed > 0)
                .map(|r| {
                    format!(
                        "{}: missed vblanks by cause (m3-plan 3 の 52): {}",
                        r.head,
                        split(r)
                    )
                })
                .collect();
            let all = b.all();
            expected.push(format!(
                "all heads: missed vblanks by cause: {}; kokeWM's {} (s7a-baseline needs 0: \
                 m3-plan 2.1 の 9)",
                split(&all),
                all.cpu + all.gpu
            ));
            let summary = tty_run_script::stats_summary(&artifacts, &format!("{n}.log"), stats);
            let by_cause: Vec<&String> = summary
                .iter()
                .filter(|l| l.contains("missed vblanks by cause"))
                .collect();
            assert_eq!(by_cause, expected.iter().collect::<Vec<_>>(), "{stats}");
        }
    }

    /// [`two_heads`] with DP-2's frame `seq` planned so (`fields` before its `wakeups=`).
    fn plan_dp2(seq: u64, fields: &str) -> String {
        plan_lines(&two_heads(), seq, fields)
    }

    /// `text` with DP-2's frame `seq` planned so.
    fn plan_lines(text: &str, seq: u64, fields: &str) -> String {
        text.lines()
            .map(|l| {
                if l.starts_with(&format!("seq={seq} ")) && l.ends_with("output=DP-2") {
                    l.replace(" wakeups=", &format!(" {fields} wakeups=")) + "\n"
                } else {
                    format!("{l}\n")
                }
            })
            .collect()
    }

    /// M5a T3 (m5a-plan 2.1 の 8, 3 の 20): the table of each head's latency to the flip:
    /// commit to shown (the frames that are no modeset) and, of the planned frames, target to
    /// shown (negative when seen before the target), at p50, p95 and p99; and the reasons of
    /// the planned frames' starts.
    #[test]
    fn the_shown_table_gives_commit_and_target_to_shown() {
        let mut text = String::new();
        for seq in 1..=100 {
            let flip = 1000.0 + 16.0 * seq as f64;
            let mut l = line(
                "DP-2",
                seq,
                100 + seq as u32,
                [flip, flip - 10.0, flip - 9.0, flip - 11.0],
                2000,
            );
            if seq > 50 {
                let target = ((flip - (seq - 51) as f64 * 0.01) * 1e6).round() as u64;
                l = l.replace(
                    " wakeups=",
                    &format!(
                        " target={target} class=composite estimate=4000000 \
                         start_reason=planned start_offset=100000 refresh=fixed \
                         interval=16000000 wakeups="
                    ),
                );
            }
            text += &l;
        }
        for seq in 1..=3 {
            let flip = 1000.0 + 16.0 * seq as f64;
            text += &line(
                "HDMI-A-1",
                seq,
                200 + seq as u32,
                [flip, flip - 10.0, flip - 9.0, flip - 11.0],
                2000,
            )
            .replace(
                " wakeups=",
                &format!(
                    " target={} class=composite start_reason=not-later refresh=fixed \
                     interval=16000000 wakeups=",
                    ((flip + 1.0) * 1e6) as u64
                ),
            );
        }
        let b = Baseline::of_stats(&text).unwrap();
        assert_eq!(
            b.shown_table(),
            [
                "head      shown  commit-shown p50/p95/p99  planned  target-shown p50/p95/p99",
                "DP-2         99         9.000/9.000/9.000       50         0.250/0.470/0.490",
                "HDMI-A-1      2         9.000/9.000/9.000        3      -1.000/-1.000/-1.000",
            ]
        );
        assert_eq!(
            b.start_reasons(),
            ["DP-2: planned 50", "HDMI-A-1: not-later 3"]
        );
        let unplanned = Baseline::of_stats(&two_heads()).unwrap();
        assert!(unplanned.start_reasons().is_empty());
        assert_eq!(
            unplanned.shown_table()[1]
                .split_whitespace()
                .collect::<Vec<_>>(),
            ["DP-2", "6", "9.000/29.000/29.000", "0", "-"],
            "frames 6 and 7 flipped 16 and 29 ms after their commits"
        );
    }

    /// A stats file whose one head names no output is "the head"; a malformed one is an
    /// error; a run without frames has an empty table of zeros.
    #[test]
    fn a_stats_file_without_outputs_or_frames() {
        let text = on_time("X", 100, 1).replace(" output=X", "")
            + &on_time("X", 100, 2).replace(" output=X", "");
        let b = Baseline::of_stats(&text).unwrap();
        assert_eq!(
            b.misses_table()[1]
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>(),
            ["the", "head", "1"]
        );
        assert!(Baseline::of_stats("seq=x\n").is_err());
        let empty = Baseline::of_stats("").unwrap();
        assert_eq!(empty.compositor_misses(), 0);
        assert_eq!(
            empty.misses_table().last().unwrap(),
            "all           0       0            0           0           0             0              0            0"
        );
    }
}
