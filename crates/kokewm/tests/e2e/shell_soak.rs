// SPDX-License-Identifier: GPL-3.0-or-later
//! The plan and the verdict of the shell's soak (m6-plan 2.1 の 10, F2, 付録 C の C-24;
//! `headless_shell_soak` runs it): when its quiets come, and what its samples (each taken in a
//! quiet: [`ShellSample`]) must show. The first quarter of the run settles (at least 5
//! minutes, or half of a shorter run); after it, no kind
//! may hold more than it held at most while settling, and kokewm's resident memory may not
//! grow past a bound (nor, over an hour or more, climb faster than a slope).
//!
//! The kinds kept within a byte budget are the exception ([`BYTE_BUDGETS`]): the decorations'
//! text rasters (m6-plan 4.11; `app::ui::text_cache`), whose released ones stay in LRUs, so
//! their counts grow with every new raster a run draws (another colour while the mark's
//! colour springs after a reload, another quarter of a px) until a budget drops the oldest,
//! and the glasses' blurs (`koke_render::BLUR_BYTES` an output, J-4835), whose count moves
//! with the sizes a frame blurs. They are judged by their bytes against that budget, and the
//! kinds that count every texture of the renderer ([`COUNTS_TEXT_TOO`]) with the text's
//! textures taken out. The GPU text rasters are judged by their count too
//! ([`TEXT_COUNT_BUDGET`]): their LRU holds at most [`TEXT_LRU_COUNT`], and each one's texture
//! costs the driver's objects besides its bytes, so the resident memory climbs while the LRU
//! fills; a gate's run judges its slope from the quiet at which the LRU is full, if half an
//! hour or more of it is left, else over all of it after the settling (J-4799).

use std::collections::BTreeMap;
use std::time::Duration;

use crate::shell_ipc::Kind;

/// One sample of the soak, taken in a quiet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShellSample {
    /// Since the run began.
    pub(crate) at: Duration,
    /// kokewm's resident memory.
    pub(crate) rss_kib: u64,
    /// Each kind's count and bytes: the census's, and the decorations' holdings.
    pub(crate) kinds: BTreeMap<String, Kind>,
}

/// The kinds judged by their bytes, and the most bytes each may hold: the text rasters'
/// LRUs, by the LRU's budget (`TextCacheLimits::gpu_lru_bytes`,
/// `RasterCacheLimits::lru_bytes`) and the referenced rasters of the windows a quiet leaves
/// (4 MiB); the effect cache (the glasses' blurs: the soak's glass has no other backdrop), by
/// each output's blur budget (J-4835).
pub(crate) const BYTE_BUDGETS: [(&str, u64); 3] = [
    (UI_TEXT, (32 + 4) << 20),
    ("ui.text.raster_bytes", (16 + 4) << 20),
    (
        "gpu.image.effect_cache",
        SOAK_OUTPUTS * koke_render::BLUR_BYTES,
    ),
];
/// The text rasters' GPU textures.
const UI_TEXT: &str = "gpu.image.ui_text";
/// The most unreferenced GPU text rasters (`TextCacheLimits::gpu_lru_count`).
pub(crate) const TEXT_LRU_COUNT: u64 = 128;
/// The most GPU text rasters a quiet may hold: the LRU's count and the referenced rasters of
/// the windows a quiet leaves (64).
pub(crate) const TEXT_COUNT_BUDGET: u64 = TEXT_LRU_COUNT + 64;
/// The soak's outputs (`headless_shell_soak`'s `--outputs`), each with a blur budget.
pub(crate) const SOAK_OUTPUTS: u64 = 2;
/// The kinds that count the text rasters' GPU textures among their own.
pub(crate) const COUNTS_TEXT_TOO: [&str; 2] = ["gpu.image.compositor", "vk_smithay.textures"];

/// The gate's soak: two hours (m6-plan 6.1, 7.0).
pub(crate) const GATE_LENGTH: Duration = Duration::from_secs(2 * 3600);
/// How many quiets a run has, and the shortest time between two.
const QUIETS: u32 = 24;
const MIN_QUIET_EVERY: Duration = Duration::from_secs(20);
/// The shortest settling (see [`SoakPlan::settling`]).
const MIN_SETTLING: Duration = Duration::from_secs(5 * 60);
/// How much more resident memory than its most while settling kokewm may hold after it.
pub(crate) const RSS_GROWTH_KIB: u64 = 16 * 1024;
/// How fast its resident memory may climb after settling, judged on an hour or more of it
/// (m6-plan 2.1 の 10: 1 MiB an hour).
pub(crate) const RSS_SLOPE_KIB_PER_HOUR: f64 = 1024.0;
const SLOPE_SPAN: Duration = Duration::from_secs(3600);
/// The least time from the quiet at which the text LRU is full to the run's end that its
/// slope is judged on alone.
const MIN_JUDGED_SPAN: Duration = Duration::from_secs(30 * 60);

/// When a soak of `length` takes its samples.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SoakPlan {
    length: Duration,
}

impl SoakPlan {
    /// A soak that runs for `length`.
    pub(crate) fn new(length: Duration) -> Self {
        Self { length }
    }

    /// How long it runs.
    pub(crate) fn length(&self) -> Duration {
        self.length
    }

    /// The time between two quiets: a 24th of the run, at least 20 s.
    pub(crate) fn quiet_every(&self) -> Duration {
        (self.length / QUIETS).max(MIN_QUIET_EVERY)
    }

    /// The first quarter of the run, whose samples bound the rest's: at least 5 minutes, or
    /// half of a run shorter than 10 (the text rasters' LRUs fill in about 3 minutes at the
    /// soak's pace).
    pub(crate) fn settling(&self) -> Duration {
        (self.length / 4).max(MIN_SETTLING.min(self.length / 2))
    }

    /// The run's length as its verdict names it: a shorter run than the gate's is a short
    /// form, not the gate's soak.
    pub(crate) fn describe(&self) -> String {
        let minutes = self.length.as_secs() / 60;
        if self.length < GATE_LENGTH {
            format!(
                "the soak ran {minutes} min, shorter than the gate's {} min: a short form, \
                 not the gate's soak",
                GATE_LENGTH.as_secs() / 60
            )
        } else {
            format!("the soak ran {minutes} min")
        }
    }
}

/// The verdict on `samples` (in the order they were taken) of a run of `plan`.
pub(crate) fn verdict(plan: &SoakPlan, samples: &[ShellSample]) -> Result<(), Vec<String>> {
    let (early, late): (Vec<&ShellSample>, Vec<&ShellSample>) =
        samples.iter().partition(|s| s.at < plan.settling());
    if early.is_empty() || late.len() < 2 {
        return Err(vec![format!(
            "{} sample(s) while settling and {} after it: the soak was not judged (it needs one \
             and two)",
            early.len(),
            late.len()
        )]);
    }
    let mut failed = Vec::new();
    for s in samples {
        for (kind, budget) in BYTE_BUDGETS {
            let bytes = s.kinds.get(kind).map_or(0, |k| k.bytes);
            if bytes > budget {
                failed.push(format!(
                    "at {:?} {kind} held {bytes} bytes, more than its budget ({budget})",
                    s.at
                ));
            }
        }
        let texts = text_rasters(s);
        if texts > TEXT_COUNT_BUDGET {
            failed.push(format!(
                "at {:?} {UI_TEXT} held {texts}, more than its count's budget \
                 ({TEXT_COUNT_BUDGET})",
                s.at
            ));
        }
    }
    let bound = |kind: &str| early.iter().map(|s| own_count(s, kind)).max().unwrap_or(0);
    for s in &late {
        for kind in s.kinds.keys() {
            if BYTE_BUDGETS.iter().any(|(budgeted, _)| budgeted == kind) {
                continue;
            }
            let n = own_count(s, kind);
            if n > bound(kind) {
                let besides = if COUNTS_TEXT_TOO.contains(&kind.as_str()) {
                    " besides the text's"
                } else {
                    ""
                };
                failed.push(format!(
                    "at {:?} {kind} held {n}{besides}, more than its most while settling ({})",
                    s.at,
                    bound(kind)
                ));
            }
        }
    }
    let settled_rss = early.iter().map(|s| s.rss_kib).max().unwrap_or(0);
    let late_rss = late.iter().map(|s| s.rss_kib).max().unwrap_or(0);
    if late_rss > settled_rss + RSS_GROWTH_KIB {
        failed.push(format!(
            "the resident memory reached {late_rss} KiB after settling, more than its most while \
             settling ({settled_rss} KiB) and {RSS_GROWTH_KIB} KiB"
        ));
    }
    let span = late[late.len() - 1].at - late[0].at;
    if span >= SLOPE_SPAN {
        // The text LRU's rasters cost the driver's objects besides their bytes: while it
        // fills its count after the settling, that climb is the growth bound's (J-4799). A
        // run whose LRU fills too late for half an hour after it is judged on all of it.
        let last = late[late.len() - 1].at;
        let full = late
            .iter()
            .position(|s| text_rasters(s) >= TEXT_LRU_COUNT)
            .filter(|&i| last - late[i].at >= MIN_JUDGED_SPAN)
            .unwrap_or(0);
        let judged = &late[full..];
        let points: Vec<(f64, f64)> = judged
            .iter()
            .map(|s| (s.at.as_secs_f64() / 3600.0, s.rss_kib as f64))
            .collect();
        if let Some(slope) = slope(&points)
            && slope > RSS_SLOPE_KIB_PER_HOUR
        {
            failed.push(format!(
                "the resident memory climbed {slope:.0} KiB an hour after settling{}, over \
                 {RSS_SLOPE_KIB_PER_HOUR}",
                if full > 0 {
                    format!(" (from {:?}, when the text LRU was full)", judged[0].at)
                } else {
                    String::new()
                }
            ));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed)
    }
}

/// The text rasters' GPU textures in `s`: the referenced ones and the LRU's.
fn text_rasters(s: &ShellSample) -> u64 {
    s.kinds.get(UI_TEXT).map_or(0, |k| k.count)
}

/// `kind`'s count in `s`, without the text rasters' textures for a kind that counts them too.
fn own_count(s: &ShellSample, kind: &str) -> u64 {
    let count = |kind: &str| s.kinds.get(kind).map_or(0, |k| k.count);
    if COUNTS_TEXT_TOO.contains(&kind) {
        count(kind).saturating_sub(count(UI_TEXT))
    } else {
        count(kind)
    }
}

/// What a run of the soak churned besides its windows (m6-plan 2.1 の 10): the policy's hot
/// reloads, the workspaces' switches, the output configurations applied (the headless
/// backend refuses each: its outputs stay as `--outputs` made them) and the subscriptions
/// (the shell's clients and an IPC subscriber, bound for each stretch between two quiets).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Churn {
    /// The policy's source saved anew, and the generations the launcher ran on trial (the
    /// first, the copied source's, among them).
    pub(crate) reloads: u64,
    pub(crate) trials: u64,
    /// The workspace commits that took effect.
    pub(crate) switches: u64,
    /// The output configurations applied, and those kokeWM answered `failed`.
    pub(crate) configurations: u64,
    pub(crate) refused: u64,
    /// The stretches the shell's clients and the subscriber were bound for.
    pub(crate) subscriptions: u64,
}

impl Churn {
    /// What the run did not churn as it should: a reload the launcher did not run (but the
    /// last, which may still be building), no switch or subscription, a configuration not
    /// refused.
    pub(crate) fn failures(&self) -> Vec<String> {
        let mut failed = Vec::new();
        if self.reloads == 0 {
            failed.push("no reload of the policy's source".to_owned());
        } else if self.trials < self.reloads {
            failed.push(format!(
                "the launcher ran {} generations on trial for the first source and {} reloads",
                self.trials, self.reloads
            ));
        }
        if self.switches == 0 {
            failed.push("no workspace switch".to_owned());
        }
        if self.configurations == 0 {
            failed.push("no output configuration applied".to_owned());
        } else if self.refused != self.configurations {
            failed.push(format!(
                "{} of {} output configurations were not refused (failed)",
                self.configurations - self.refused.min(self.configurations),
                self.configurations
            ));
        }
        if self.subscriptions == 0 {
            failed.push("no stretch with the shell's clients subscribed".to_owned());
        }
        failed
    }
}

/// What a stretch of the soak counts at its start (its save declared) and again at its quiet
/// ([`Stretch`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StretchCounts {
    /// Each output's blurs since the GPU device was made (`kokectl effects status`).
    pub(crate) blurs: BTreeMap<String, u64>,
    /// kokeWM's rebuild requests and the host's answer batches so far (kokewm's log).
    pub(crate) rebuilds_asked: u64,
    pub(crate) rebuilds_answered: u64,
}

/// The kept window's retitles of a stretch, and how many of them its decoration followed
/// (its tree marks the titles that end with "two").
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TitleFollow {
    pub(crate) retitles: u64,
    pub(crate) followed: u64,
}

/// The rebuilds kokeWM asks for at least in a cycle: the maps of its two windows ask once
/// each. The kept window's retitle asks once more (all but a run's first cycle), and the
/// first window's retitle mostly reaches kokeWM with its close and asks nothing (a 10-minute
/// run: 3,631 asks in 1,191 cycles, 38 of them a second ask of a cycle's window). The
/// retitles are judged by their follow ([`TitleFollow`]), not by this count; a stretch's
/// redeclaration asks once a window, far from enough on its own.
pub(crate) const REBUILDS_A_CYCLE: u64 = 2;

/// One stretch of the soak between two quiets: the glass and the rebuilds must go on through
/// the whole run, not only once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stretch {
    /// The outputs whose glass must blur in every stretch.
    pub(crate) outputs: Vec<String>,
    pub(crate) start: StretchCounts,
    pub(crate) quiet: StretchCounts,
    /// The stretch's cycles, and the kept window's retitles in them.
    pub(crate) cycles: u64,
    pub(crate) titles: TitleFollow,
}

impl Stretch {
    /// What the stretch did not do (one sentence each): an output whose glass blurred no
    /// more, fewer rebuilds asked than [`REBUILDS_A_CYCLE`] a cycle, none answered, a retitle
    /// of the kept window its decoration did not follow (or none at all).
    pub(crate) fn failures(&self) -> Vec<String> {
        let (start, quiet) = (&self.start, &self.quiet);
        let mut failed = Vec::new();
        for output in &self.outputs {
            let before = start.blurs.get(output).copied().unwrap_or(0);
            match quiet.blurs.get(output) {
                Some(&after) if after > before => {}
                Some(&after) => failed.push(format!(
                    "{output}: no blur computed during this stretch ({before} blurs, then {after})"
                )),
                None => failed.push(format!(
                    "{output}: no blur computed during this stretch (none at its quiet)"
                )),
            }
        }
        let asked = quiet.rebuilds_asked.saturating_sub(start.rebuilds_asked);
        if asked == 0 || asked < REBUILDS_A_CYCLE * self.cycles {
            failed.push(format!(
                "kokeWM asked for {asked} rebuilds in {} cycles (at least {REBUILDS_A_CYCLE} a \
                 cycle)",
                self.cycles
            ));
        }
        if quiet.rebuilds_answered <= start.rebuilds_answered {
            failed.push(format!(
                "the host answered no rebuild in the stretch ({} batches then {})",
                start.rebuilds_answered, quiet.rebuilds_answered
            ));
        }
        if self.titles.retitles == 0 || self.titles.followed < self.titles.retitles {
            failed.push(format!(
                "the kept window's decoration followed {} of its {} retitles in the stretch",
                self.titles.followed, self.titles.retitles
            ));
        }
        failed
    }
}

/// The slope of the least-squares line through `points` (none for fewer than two distinct
/// x).
fn slope(points: &[(f64, f64)]) -> Option<f64> {
    let n = points.len() as f64;
    let mean_x = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mean_x).powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mean_x) * (p.1 - mean_y)).sum();
    (points.len() >= 2 && sxx > 0.0).then(|| sxy / sxx)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60;

    /// The value of `field` in `TextCacheLimits::default` of kokewm-core's text cache (which
    /// this crate cannot see: it is `pub(crate)`): a number, or a number shifted left.
    fn product_text_limit(field: &str) -> u64 {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../kokewm-core/src/app/ui/text_cache.rs");
        let text = std::fs::read_to_string(&path).expect("kokewm-core's text cache");
        let default = text
            .split_once("impl Default for TextCacheLimits")
            .expect("TextCacheLimits::default")
            .1;
        let value = default
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("{field}: ")))
            .unwrap_or_else(|| panic!("no {field} in TextCacheLimits::default"))
            .trim_end_matches(',');
        let number = |n: &str| {
            n.trim()
                .parse::<u64>()
                .unwrap_or_else(|e| panic!("{n}: {e}"))
        };
        match value.split_once("<<") {
            Some((n, shift)) => number(n) << number(shift),
            None => number(value),
        }
    }

    /// The soak's copies of the GPU text cache's limits are the product's defaults: the LRU's
    /// count, and its bytes under the texts' byte budget (the SK verifier's open item; J-4905).
    #[test]
    fn the_soak_s_copies_of_the_text_limits_are_the_product_s() {
        assert_eq!(TEXT_LRU_COUNT, product_text_limit("gpu_lru_count"));
        let budget = BYTE_BUDGETS
            .iter()
            .find(|(kind, _)| *kind == UI_TEXT)
            .expect("the texts' budget")
            .1;
        assert_eq!(budget, product_text_limit("gpu_lru_bytes") + (4 << 20));
    }

    fn kinds(census: &[(&str, u64)]) -> BTreeMap<String, Kind> {
        census
            .iter()
            .map(|&(k, n)| {
                (
                    k.to_owned(),
                    Kind {
                        count: n,
                        bytes: n * 4096,
                    },
                )
            })
            .collect()
    }

    fn sample(minute: u64, rss_kib: u64, census: &[(&str, u64)]) -> ShellSample {
        ShellSample {
            at: Duration::from_secs(minute * MIN),
            rss_kib,
            kinds: kinds(census),
        }
    }

    /// Two hours sampled every 5 minutes, all alike.
    fn steady(census: &[(&str, u64)]) -> Vec<ShellSample> {
        (1..=24).map(|i| sample(i * 5, 200_000, census)).collect()
    }

    fn gate() -> SoakPlan {
        SoakPlan::new(GATE_LENGTH)
    }

    fn set(s: &mut ShellSample, kind: &str, count: u64, bytes: u64) {
        s.kinds.insert(kind.into(), Kind { count, bytes });
    }

    #[test]
    fn the_gates_soak_has_its_quiets_every_five_minutes_and_settles_for_half_an_hour() {
        assert_eq!(gate().quiet_every(), Duration::from_secs(5 * MIN));
        assert_eq!(gate().settling(), Duration::from_secs(30 * MIN));
        let short = SoakPlan::new(Duration::from_secs(4 * MIN));
        assert_eq!(short.quiet_every(), Duration::from_secs(20));
        assert!(
            short.describe().contains("short form"),
            "{}",
            short.describe()
        );
    }

    /// A shorter run settles for 5 minutes, or half of it: the text rasters' LRUs fill in
    /// about 3 minutes at the soak's pace.
    #[test]
    fn a_short_form_settles_for_five_minutes_or_half_of_it() {
        let settling = |minutes: u64| SoakPlan::new(Duration::from_secs(minutes * MIN)).settling();
        assert_eq!(settling(15), Duration::from_secs(5 * MIN));
        assert_eq!(settling(8), Duration::from_secs(4 * MIN));
        assert_eq!(settling(40), Duration::from_secs(10 * MIN));
        assert!(!gate().describe().contains("short form"));
    }

    #[test]
    fn a_steady_run_passes() {
        let census = [("clients", 1), ("toplevels", 1), ("ui.nodes", 12)];
        assert_eq!(verdict(&gate(), &steady(&census)), Ok(()));
    }

    #[test]
    fn a_kind_that_holds_more_than_it_did_while_settling_fails() {
        let mut samples = steady(&[("ui.nodes", 12)]);
        set(&mut samples[20], "ui.nodes", 13, 0);
        set(&mut samples[21], "policy.images", 1, 0);
        let failed = verdict(&gate(), &samples).expect_err("the growth fails");
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert!(failed[0].contains("ui.nodes held 13"), "{failed:?}");
        assert!(failed[1].contains("policy.images held 1"), "{failed:?}");
    }

    #[test]
    fn a_kind_that_falls_after_settling_passes() {
        let mut samples = steady(&[("ui.nodes", 12)]);
        set(&mut samples[1], "ui.nodes", 20, 0);
        samples[20].kinds.remove("ui.nodes");
        assert_eq!(verdict(&gate(), &samples), Ok(()));
    }

    /// The text rasters' LRUs fill after the settling, the renderer's counts with them: within
    /// their budgets, that passes.
    #[test]
    fn the_text_lrus_may_fill_within_their_budgets() {
        let mut samples = steady(&[
            ("gpu.image.ui_text", 90),
            ("ui.text.raster_bytes", 1),
            ("gpu.image.compositor", 92),
            ("vk_smithay.textures", 93),
        ]);
        for (i, s) in samples.iter_mut().enumerate().skip(6) {
            let text = 60 + 5 * i as u64;
            set(s, "gpu.image.ui_text", text, text * 4096);
            set(s, "ui.text.raster_bytes", 1, text * 4096);
            set(s, "gpu.image.compositor", text + 2, 0);
            set(s, "vk_smithay.textures", text + 3, 0);
        }
        assert_eq!(verdict(&gate(), &samples), Ok(()));
    }

    #[test]
    fn a_text_lru_past_its_budget_fails() {
        let mut samples = steady(&[("gpu.image.ui_text", 90), ("ui.text.raster_bytes", 1)]);
        set(
            &mut samples[20],
            "gpu.image.ui_text",
            90,
            BYTE_BUDGETS[0].1 + 1,
        );
        set(
            &mut samples[21],
            "ui.text.raster_bytes",
            1,
            BYTE_BUDGETS[1].1 + 1,
        );
        let failed = verdict(&gate(), &samples).expect_err("past the budgets");
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert!(failed[0].contains("gpu.image.ui_text held"), "{failed:?}");
        assert!(failed[0].contains("bytes"), "{failed:?}");
        assert!(
            failed[1].contains("ui.text.raster_bytes held"),
            "{failed:?}"
        );
    }

    /// J-4835: the glasses' blurs are held within the blur budget's bytes (each output's
    /// `BLUR_BYTES`), not a count: one more small image in a quiet passes.
    #[test]
    fn the_effect_cache_may_hold_another_blur_within_the_budget() {
        let mut samples = steady(&[("gpu.image.effect_cache", 8)]);
        set(
            &mut samples[20],
            "gpu.image.effect_cache",
            9,
            9 * 4096 + 8192,
        );
        assert_eq!(verdict(&gate(), &samples), Ok(()));
    }

    #[test]
    fn the_effect_cache_past_the_blur_budget_fails() {
        let mut samples = steady(&[("gpu.image.effect_cache", 8)]);
        let budget = SOAK_OUTPUTS * koke_render::BLUR_BYTES;
        set(&mut samples[21], "gpu.image.effect_cache", 8, budget + 1);
        let failed = verdict(&gate(), &samples).expect_err("past the budget");
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed[0].contains("gpu.image.effect_cache held") && failed[0].contains("budget"),
            "{failed:?}"
        );
    }

    /// Two hours sampled every 5 minutes whose text rasters fill the LRU's count at `full`
    /// minutes (below it until then), and whose resident memory climbs `filling` KiB an hour
    /// from the settling's end until then and `after` KiB an hour from then on.
    fn filling_lru(full: u64, filling: u64, after: u64) -> Vec<ShellSample> {
        (1..=24)
            .map(|i: u64| {
                let minute = i * 5;
                let filled = minute.min(full).saturating_sub(30) * filling / 60;
                let climbed = minute.saturating_sub(full) * after / 60;
                let text = if minute >= full {
                    TEXT_LRU_COUNT
                } else {
                    (60 + minute).min(TEXT_LRU_COUNT - 1)
                };
                let mut s = sample(minute, 200_000 + filled + climbed, &[]);
                set(&mut s, "gpu.image.ui_text", text, text * 4096);
                s
            })
            .collect()
    }

    /// J-4799: the text rasters' LRU is bounded in its count too (`gpu_lru_count`), and each
    /// raster's texture costs the driver's objects besides its bytes: the resident memory
    /// that climbs while it fills after the settling is judged by the growth bound, and its
    /// slope from the quiet at which the LRU is full.
    #[test]
    fn resident_memory_is_judged_on_its_slope_once_the_text_lru_is_full() {
        let samples = filling_lru(50, 12 * 1024, 0);
        assert_eq!(verdict(&gate(), &samples), Ok(()));
    }

    #[test]
    fn resident_memory_that_climbs_after_the_text_lru_is_full_fails() {
        let samples = filling_lru(50, 12 * 1024, 3 * 1024);
        let failed = verdict(&gate(), &samples).expect_err("the slope fails");
        assert!(failed.iter().any(|f| f.contains("an hour")), "{failed:?}");
    }

    /// A gate's run whose text LRU fills less than half an hour before its end is judged on
    /// its slope over all of it after the settling, as a run whose LRU does not fill.
    #[test]
    fn a_text_lru_that_fills_late_leaves_the_slope_to_all_of_the_run() {
        let flat = filling_lru(120, 0, 0);
        assert_eq!(verdict(&gate(), &flat), Ok(()));
        let climbing = filling_lru(115, 6 * 1024, 0);
        let failed = verdict(&gate(), &climbing).expect_err("the slope fails");
        assert!(failed.iter().any(|f| f.contains("an hour")), "{failed:?}");
    }

    #[test]
    fn a_text_lru_past_its_count_fails() {
        let mut samples = steady(&[("gpu.image.ui_text", 90)]);
        let count = TEXT_COUNT_BUDGET + 1;
        set(&mut samples[20], "gpu.image.ui_text", count, count * 4096);
        let failed = verdict(&gate(), &samples).expect_err("past the count");
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed[0].contains("gpu.image.ui_text held") && failed[0].contains("count"),
            "{failed:?}"
        );
    }

    /// The renderer's counts without the text's textures still may not grow.
    #[test]
    fn a_renderers_count_that_grows_past_the_text_fails() {
        let mut samples = steady(&[("gpu.image.ui_text", 90), ("gpu.image.compositor", 92)]);
        set(&mut samples[20], "gpu.image.ui_text", 100, 100 * 4096);
        set(&mut samples[20], "gpu.image.compositor", 103, 0);
        let failed = verdict(&gate(), &samples).expect_err("one more of its own");
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed[0].contains("gpu.image.compositor held 3 besides the text's"),
            "{failed:?}"
        );
    }

    #[test]
    fn resident_memory_past_the_growth_bound_fails() {
        let mut samples = steady(&[]);
        samples[23].rss_kib = 200_000 + RSS_GROWTH_KIB + 1;
        let failed = verdict(&gate(), &samples).expect_err("the growth fails");
        assert!(
            failed.iter().any(|f| f.contains("resident memory")),
            "{failed:?}"
        );
    }

    #[test]
    fn resident_memory_that_climbs_over_an_hour_fails_within_the_growth_bound() {
        // 3 MiB an hour from the settling's end: 4.5 MiB in all, under the growth bound.
        let samples: Vec<ShellSample> = (1..=24)
            .map(|i: u64| {
                let minute = i * 5;
                let climbed = minute.saturating_sub(30) * 3 * 1024 / 60;
                sample(minute, 200_000 + climbed, &[])
            })
            .collect();
        let failed = verdict(&gate(), &samples).expect_err("the slope fails");
        assert!(failed.iter().any(|f| f.contains("an hour")), "{failed:?}");
    }

    /// m6-plan 2.1 の 10: at most 1 MiB an hour.
    #[test]
    fn resident_memory_that_climbs_a_mebibyte_and_a_half_an_hour_fails() {
        let samples: Vec<ShellSample> = (1..=24)
            .map(|i: u64| {
                let minute = i * 5;
                let climbed = minute.saturating_sub(30) * 3 * 1024 / 120;
                sample(minute, 200_000 + climbed, &[])
            })
            .collect();
        let failed = verdict(&gate(), &samples).expect_err("the slope fails");
        assert!(failed.iter().any(|f| f.contains("an hour")), "{failed:?}");
    }

    fn churned() -> Churn {
        Churn {
            reloads: 24,
            trials: 25,
            switches: 4000,
            configurations: 24,
            refused: 24,
            subscriptions: 24,
        }
    }

    #[test]
    fn a_run_that_churned_everything_passes() {
        assert!(churned().failures().is_empty());
        // The last reload may still be building when the run ends.
        let building = Churn {
            trials: 24,
            ..churned()
        };
        assert!(building.failures().is_empty(), "{:?}", building.failures());
    }

    #[test]
    fn a_run_that_missed_a_kind_of_churn_fails() {
        for (what, churn) in [
            (
                "reload",
                Churn {
                    trials: 23,
                    ..churned()
                },
            ),
            (
                "reload",
                Churn {
                    reloads: 0,
                    trials: 1,
                    ..churned()
                },
            ),
            (
                "switch",
                Churn {
                    switches: 0,
                    ..churned()
                },
            ),
            (
                "configuration",
                Churn {
                    refused: 23,
                    ..churned()
                },
            ),
            (
                "configuration",
                Churn {
                    configurations: 0,
                    refused: 0,
                    ..churned()
                },
            ),
            (
                "subscri",
                Churn {
                    subscriptions: 0,
                    ..churned()
                },
            ),
        ] {
            let failures = churn.failures();
            assert!(
                failures.iter().any(|f| f.contains(what)),
                "{churn:?}: {failures:?}"
            );
        }
    }

    #[test]
    fn a_short_form_is_judged_on_its_growth_and_not_on_a_slope() {
        let short = SoakPlan::new(Duration::from_secs(4 * MIN));
        let samples: Vec<ShellSample> = (1..=12)
            .map(|i| ShellSample {
                at: Duration::from_secs(i * 20),
                rss_kib: 200_000 + i * 512,
                kinds: BTreeMap::new(),
            })
            .collect();
        assert_eq!(verdict(&short, &samples), Ok(()));
    }

    #[test]
    fn a_run_without_samples_on_both_sides_of_the_settling_is_not_judged() {
        let failed = verdict(&gate(), &steady(&[])[..5]).expect_err("not judged");
        assert!(failed[0].contains("not judged"), "{failed:?}");
        let failed = verdict(&gate(), &steady(&[])[6..]).expect_err("not judged");
        assert!(failed[0].contains("not judged"), "{failed:?}");
    }

    const OUTPUTS: [&str; 2] = ["HEADLESS-1", "HEADLESS-2"];
    const CYCLES: u64 = 10;

    fn counts(blurs: [u64; 2], asked: u64, answered: u64) -> StretchCounts {
        StretchCounts {
            blurs: OUTPUTS
                .iter()
                .zip(blurs)
                .map(|(o, n)| ((*o).to_owned(), n))
                .collect(),
            rebuilds_asked: asked,
            rebuilds_answered: answered,
        }
    }

    const FOLLOWED: TitleFollow = TitleFollow {
        retitles: CYCLES,
        followed: CYCLES,
    };

    /// A stretch of [`CYCLES`] cycles from `start` to `quiet`, every retitle followed.
    fn stretch(start: StretchCounts, quiet: StretchCounts) -> Stretch {
        Stretch {
            outputs: OUTPUTS.map(str::to_owned).to_vec(),
            start,
            quiet,
            cycles: CYCLES,
            titles: FOLLOWED,
        }
    }

    #[test]
    fn a_stretch_that_blurs_and_rebuilds_all_along_passes() {
        let start = counts([100, 40], 10, 8);
        let quiet = counts([180, 75], 10 + REBUILDS_A_CYCLE * CYCLES, 25);
        assert_eq!(stretch(start, quiet).failures(), Vec::<String>::new());
    }

    /// An output whose glass falls to its tint (or never drew one) blurs no more.
    #[test]
    fn a_stretch_whose_output_blurs_no_more_fails() {
        let start = counts([100, 40], 10, 8);
        let failed = stretch(start.clone(), counts([180, 40], 40, 25)).failures();
        assert_eq!(
            failed,
            ["HEADLESS-2: no blur computed during this stretch (40 blurs, then 40)"]
        );
        let mut gone = counts([180, 75], 40, 25);
        gone.blurs.remove("HEADLESS-2");
        let failed = stretch(start, gone).failures();
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed[0].starts_with("HEADLESS-2: no blur computed during this stretch"),
            "{failed:?}"
        );
    }

    #[test]
    fn a_stretch_without_new_rebuilds_or_answers_fails() {
        let start = counts([100, 40], 10, 8);
        let failed = stretch(start.clone(), counts([180, 75], 10, 25)).failures();
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(failed[0].contains("asked"), "{failed:?}");
        let failed = stretch(start, counts([180, 75], 30, 8)).failures();
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(failed[0].contains("answered"), "{failed:?}");
    }

    /// The redeclaration's rebuilds (one a window) do not stand for the cycles': a stretch
    /// asks for at least [`REBUILDS_A_CYCLE`] a cycle.
    #[test]
    fn a_stretch_that_asks_fewer_than_two_rebuilds_a_cycle_fails() {
        let start = counts([100, 40], 10, 8);
        let short = 10 + REBUILDS_A_CYCLE * CYCLES - 1;
        let failed = stretch(start.clone(), counts([180, 75], short, 25)).failures();
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed[0].contains(&format!("{} rebuilds in {CYCLES} cycles", short - 10)),
            "{failed:?}"
        );
        let enough = counts([180, 75], short + 1, 25);
        assert_eq!(stretch(start, enough).failures(), Vec::<String>::new());
    }

    /// A rebuild of the redeclaration alone does not stand for the title's: the kept window's
    /// decoration must follow every retitle of the stretch, and there must be one.
    #[test]
    fn a_stretch_whose_kept_window_does_not_follow_its_title_fails() {
        let (start, quiet) = (counts([100, 40], 10, 8), counts([180, 75], 30, 25));
        for titles in [
            TitleFollow {
                retitles: CYCLES,
                followed: CYCLES - 1,
            },
            TitleFollow::default(),
        ] {
            let failed = Stretch {
                titles,
                ..stretch(start.clone(), quiet.clone())
            }
            .failures();
            assert_eq!(failed.len(), 1, "{titles:?}: {failed:?}");
            assert!(failed[0].contains("title"), "{titles:?}: {failed:?}");
        }
    }
}
