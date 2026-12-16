// SPDX-License-Identifier: GPL-3.0-or-later
//! The real-measure variant of the installs' and the publication's measurement (m7-plan C16-6;
//! P0-5's checker's note, J-5553): `install_budget` and `publish_budget` measure texts by a fixed
//! advance, so neither number holds the weight of the real `LayoutMeasure` or of C16-3's flow of
//! the measures' diffs. Here the windows draw the largest tree a host may declare (kokeWM's own),
//! their texts measured by the real text worker on the bundled test fonts (`TextService`): the
//! main loop's measure is its `LayoutMeasure`, the layout worker's is its copy, followed by the
//! notes of what each poll learned (`layouts::worker::WorkerRunner::follow`, before the loop's
//! requests), the runs it estimated asked for and the windows laid out again once their shapes
//! came, as `State::run_decorations` drives it. Each loop installs the worker's results and lays
//! out on the UI clock, then publishes what it installed as one more unit of it
//! (`Playback::published_prepared` with what the worker prepared), resizing every window every
//! loop and moving the pointer onto a window's hovered leaf or off it every 8 loops.
//!
//! The windows draw too the largest tree the loop lays out itself (CX1-7: its layout on the main
//! loop with the real measure; derived from the loop's bounds), and, as a record row, the loop
//! tree of the bound before J-5994 (256 nodes, cost 749), which the worker builds since.
//!
//! In any build, a few loops of one window run on real measures and end on the worker's tree
//! laid out as the main loop's real measure would lay it out, and the loop tree's loops lay it
//! out on the main loop. The measurement (release) reports each configuration's p99, longest
//! and median UI time of the loops that did UI work that are no UI clock exception, and apart
//! those whose texts were measured by an estimate (cold) and those whose every run was measured,
//! each with its loops, its exceptions and their units' lengths and the p99, longest and median
//! of every loop; the longest of the loops that are no exception by its index and its parts
//! (the installs', the layouts' and the publication's own time, the work before the units:
//! `ui_clock::Parts`), the exception whose unit took longest by its index and its parts, the
//! first loops, the units that waited for their estimate, within how many loops a window's
//! layout for its new size landed and within how many it got a new revision (as tool 7,
//! `drive::tests::ui_clock_budget`); the runs estimated, the installs, layouts and
//! publications, the notes sent; and, after every
//! configuration, each one's exceptions and its longest unit. It holds the p99 and the longest
//! of the loops that are no exception to C16's share ([`UI_SHARE`]; J-5552's reading, as tool
//! 7's: J-5987, J-6000), and no UI clock exception among them (T3-1). A run with no publication, no install of a worker's tree (or layout of
//! the loop's) or a window that never showed its last size once the resizes stopped measured not
//! what it says, and fails (CX1-2).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_resource::census::Census;
use koke_text::WorkerLimits;
use koke_ui::limits::MAX_NODES;
use koke_ui::{NodeId, UiPoint, WindowSize};

use super::super::{Mapped, UiWindows};
use crate::app::clock::MonotonicClock;
use crate::app::ui::atoms::WindowStates;
use crate::app::ui::layouts::LayoutRunner;
use crate::app::ui::layouts::worker::{MeasureSource, WorkerRunner};
use crate::app::ui::playback::Playback;
use crate::app::ui::revision::DeferredDrops;
use crate::app::ui::test_support::largest::{
    DRAWN, Dress, HOVERED, chains_of_seven_at_the_bound, largest, largest_loop_tree, old_loop_tree,
};
use crate::app::ui::test_support::window;
use crate::app::ui::text_cache::measure::{MeasureCopy, MeasureNote};
use crate::app::ui::text_cache::testing::{FakeTexture, library};
use crate::app::ui::text_cache::worker::TextService;
use crate::app::ui::text_cache::{TextCache, TextCacheLimits};
use crate::app::ui::ui_clock::{
    CpuTime, Spent, ThreadCpu, UI_SHARE, UiClock, UnitCounts, UnitKind, UnitRates,
};
use koke_time::Clock;

const LOOPS: usize = 400;
const CHECKED_LOOPS: usize = 8;
/// The UI clock's exceptions a run's loops may hold (T3-1: a one-off cold unit; quiet runs
/// showed at most one a run), each at most [`EXCEPTION_LINE`]; a run counts every configuration's
/// together ([`run_exceptions_over`]).
const EXCEPTIONS_ALLOWED: usize = 1;
/// The longest an exception's unit may take: J-5552's own line for it (U5's 870 µs).
const EXCEPTION_LINE: Duration = Duration::from_micros(870);
const MANY: u32 = 8;
const HEIGHT: u32 = 600;

/// The text service as `State` drives it, the layout worker's source of measures.
struct Texts {
    service: TextService,
    cache: TextCache<FakeTexture>,
    /// The notes handed to the worker.
    notes: usize,
}

impl MeasureSource for Texts {
    fn take_notes(&mut self) -> Vec<MeasureNote> {
        let notes = self.service.take_notes();
        self.notes += notes.len();
        notes
    }

    fn copy(&self) -> MeasureCopy {
        self.service.measure_copy()
    }
}

/// What one population of a configuration's loops took (CX1-7).
#[derive(Debug, Default)]
struct Population {
    /// The UI clock's reading of each loop that did UI work, sorted.
    ui: Vec<Duration>,
    /// Those of the loops that are no UI clock exception, sorted (J-5552: an exception is
    /// counted and printed, not held to the share; J-5987).
    plain: Vec<Duration>,
    /// The unit that alone overran the share of each exception, sorted.
    overran: Vec<Duration>,
}

impl Population {
    fn add(&mut self, spent: &Spent) {
        self.ui.push(spent.used);
        match spent.overran {
            Some(unit) => self.overran.push(unit),
            None => self.plain.push(spent.used),
        }
    }

    fn sort(&mut self) {
        self.ui.sort_unstable();
        self.plain.sort_unstable();
        self.overran.sort_unstable();
    }

    /// The median, p99 and longest of the loops that are no exception (zero: no loop).
    fn quantiles(&self) -> (Duration, Duration, Duration) {
        quantiles(&self.plain)
    }

    /// Why its loops are over C16's share (none: they are not): the p99 or longest of the loops
    /// that are no exception past [`UI_SHARE`], more exceptions than [`EXCEPTIONS_ALLOWED`] or
    /// one past [`EXCEPTION_LINE`] (T3-1: a unit past the share no longer hides as one), or no
    /// such loop at all (its quantiles would read zero).
    fn over(&self) -> Option<String> {
        let (_, p99, longest) = self.quantiles();
        let excepted = self.overran.len() > EXCEPTIONS_ALLOWED
            || self.overran.last().is_some_and(|u| *u > EXCEPTION_LINE);
        (self.plain.is_empty() || excepted || p99 > UI_SHARE || longest > UI_SHARE).then(|| {
            format!(
                "p99 {p99:?}, longest {longest:?} of {} loops, {} exceptions (longest unit \
                     {:?}) over {UI_SHARE:?}",
                self.plain.len(),
                self.overran.len(),
                self.overran.last()
            )
        })
    }

    fn line(&self) -> String {
        let (median, p99, longest) = self.quantiles();
        let (all_median, all_p99, all_longest) = quantiles(&self.ui);
        let units: Vec<String> = self.overran.iter().map(|d| format!("{d:?}")).collect();
        format!(
            "{} loops: p99 {p99:?}, longest {longest:?}, median {median:?} of the {} that are no \
             exception; {} UI clock exceptions (their units: [{}]; every loop: p99 {all_p99:?}, \
             longest {all_longest:?}, median {all_median:?})",
            self.ui.len(),
            self.plain.len(),
            self.overran.len(),
            units.join(", ")
        )
    }
}

/// The median, p99 and longest of `sorted` (zero: none).
fn quantiles(sorted: &[Duration]) -> (Duration, Duration, Duration) {
    if sorted.is_empty() {
        return Default::default();
    }
    (
        sorted[sorted.len() / 2],
        sorted[sorted.len() * 99 / 100],
        sorted[sorted.len() - 1],
    )
}

fn us(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64() * 1e6)
}

/// A loop's UI time and its parts, in µs (as tool 7 prints them: `ui_clock_budget`).
fn parts(spent: &Spent) -> String {
    let p = spent.parts;
    format!(
        "{} us in {} units: installs {}, layouts {}, publication {}, before the units {}",
        us(spent.used),
        spent.units,
        us(p.install),
        us(p.layout),
        us(p.publication),
        us(p.between)
    )
}

/// The first loops a report shows.
const FIRST: usize = 6;

/// What one configuration's loops took.
#[derive(Debug)]
struct Report {
    /// Every loop that did UI work.
    all: Population,
    /// Those whose texts were measured by an estimate (a run's shape still to come: cold).
    cold: Population,
    /// Those whose every run was measured.
    measured: Population,
    /// The runs measured by an estimate, asked for.
    estimated: usize,
    /// The units of each kind the loops ran.
    counts: UnitCounts,
    /// The windows the loops published.
    published: usize,
    /// The loops after the measured ones, without a change, until every window showed its last
    /// size (none: not within [`SETTLE_LOOPS`]).
    converged: Option<usize>,
    notes: usize,
    /// The longest of the loops that are no exception: its index and what it took (J-5987).
    longest: Option<(usize, Spent)>,
    /// The exception whose one unit took longest: its index and what it took.
    overran: Option<(usize, Spent)>,
    /// The UI clock's reading of the first loops, in order.
    first: Vec<Duration>,
    /// The units that waited for the next loop for their estimate.
    deferred: usize,
    /// The most loops in a row after which a window still showed its decoration laid out for
    /// another size than its own, plus one: within how many loops its layout landed.
    landed_within: usize,
    /// The most loops in a row a window showed the same revision, plus one: within how many
    /// loops a window resized every loop got a new layout (as tool 7's: the resizes' three widths
    /// recur, and a worker's layout lands a loop or more after the size it is of).
    renewed_within: usize,
}

/// The most loops a configuration waits after its measured loops for every window to show its
/// last size.
const SETTLE_LOOPS: usize = 5000;
/// The width of the windows' last size: none of the loops' ([`size`]).
const LAST_WIDTH: u32 = 820;

impl Report {
    /// Why its run measures not what it says (none: it does), its windows drawing a tree built
    /// at `place`: no publication, no install of a worker's tree or layout of a loop's, or a
    /// window that never showed its last size (CX1-2).
    fn invalid(&self, place: koke_ui::Place) -> Option<String> {
        let built = match place {
            koke_ui::Place::Worker => self.counts.install,
            koke_ui::Place::Frame => self.counts.layout,
        };
        (built == 0 || self.counts.publication == 0 || self.converged.is_none()).then(|| {
            format!(
                "{:?} built at {place:?}, converged after {:?} loops",
                self.counts, self.converged
            )
        })
    }
}

/// What one loop of a [`Rig`] did.
struct Looped {
    /// What it took.
    spent: crate::app::ui::ui_clock::Spent,
    /// The runs it measured by an estimate.
    estimated_runs: usize,
    /// The windows it published.
    published: usize,
    /// Whether it left work for later loops.
    busy: bool,
}

/// The decorations of `windows` windows of `tree`, their texts real.
struct Rig {
    ui: UiWindows<u32>,
    play: Playback,
    texts: Texts,
    runner: WorkerRunner,
    drops: DeferredDrops,
    /// What the loops' units taught of their time (J-5816 (a)).
    rates: UnitRates,
    windows: u32,
    /// The nodes of the tree the windows draw.
    nodes: usize,
}

impl Rig {
    fn new(tree: koke_ui::Tree, windows: u32) -> Self {
        let nodes = tree.len();
        // Each window is sized for its decoration's insets, as the app maps it (a tree with
        // insets of its own would otherwise wait for a configure the rig never acknowledges).
        let insets = tree.insets(DRAWN);
        let mut ui: UiWindows<u32> = UiWindows::default();
        ui.set_own(Some(Arc::new(tree)));
        for n in 1..=windows {
            ui.map(
                window(n),
                &Mapped {
                    app_id: "foot",
                    title: "t",
                    dialog: false,
                    xwayland: false,
                    decorated: true,
                    size: size(0, n),
                    states: WindowStates::default(),
                    insets,
                },
            );
        }
        Self {
            ui,
            play: Playback::default(),
            texts: Texts {
                service: TextService::new(library(), WorkerLimits::default()),
                cache: TextCache::new(&Census::default(), TextCacheLimits::default()),
                notes: 0,
            },
            runner: WorkerRunner::default(),
            drops: DeferredDrops::begin(),
            rates: UnitRates::default(),
            windows,
            nodes,
        }
    }

    /// One loop as `State::run_decorations` runs it, on a UI clock of `cpu`.
    fn one_loop(&mut self, cpu: &Rc<dyn CpuTime>) -> Looped {
        let clock = MonotonicClock;
        let mut on = UiClock::with_rates(Rc::clone(cpu), self.rates);
        if self.runner.follow(&mut self.texts).restarted {
            self.ui.worker_restarted();
        }
        let measure = self.texts.service.measure();
        let ran = self.ui.run_on(&clock, &mut on, &self.runner, &measure);
        let inexact = measure.into_inexact();
        let mut estimated_runs = inexact.len();
        // As `State::run_decorations`: the runs estimated are taken before the publication,
        // their time charged to its unit.
        self.texts.service.estimated(inexact);
        let estimated = self.ui.take_estimated();
        estimated_runs += estimated.len();
        self.texts.service.estimated(estimated);
        let now = clock.now();
        if !ran.published.is_empty() {
            let work = ran
                .published
                .iter()
                .map(|id| self.ui.publication_work(*id))
                .sum();
            on.unit(UnitKind::Publication, work, || {
                for id in &ran.published {
                    let revision = self.ui.revision(*id).cloned();
                    let prepared = self.ui.take_prepared(*id);
                    let room = self.ui.fading_room(*id);
                    self.play
                        .published_prepared(*id, revision.as_ref(), prepared, now, room);
                }
            });
        }
        self.rates = on.rates();
        let spent = on.finish();
        if self.texts.service.exchange(&mut self.texts.cache).remeasure {
            for n in 1..=self.windows {
                self.ui.remeasure(window(n));
            }
        }
        let released = self.drops.take();
        if !released.is_empty() {
            self.runner.let_go(Box::new(released));
        }
        Looped {
            spent,
            estimated_runs,
            published: ran.published.len(),
            busy: ran.busy,
        }
    }

    /// Resizes every window once more, to a size the loops never gave it, then loops without a
    /// change until every window shows its decoration laid out for it: after how many loops
    /// (none: not within [`SETTLE_LOOPS`]).
    fn until_sized(&mut self, cpu: &Rc<dyn CpuTime>) -> Option<usize> {
        let last = WindowSize {
            width: LAST_WIDTH,
            height: HEIGHT,
        };
        for n in 1..=self.windows {
            self.ui.resized(window(n), last);
        }
        for round in 0..SETTLE_LOOPS {
            let sized = (1..=self.windows).all(|n| {
                self.ui
                    .revision(window(n))
                    .is_some_and(|r| r.layout().window() == last)
            });
            if sized {
                return Some(round);
            }
            self.one_loop(cpu);
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// Before loop `round`: every window resized, the pointer onto a window's hovered leaf or
    /// off it every 8 loops.
    fn churn(&mut self, round: usize) {
        for n in 1..=self.windows {
            self.ui.resized(window(n), size(round, n));
        }
        if round.is_multiple_of(8) {
            let n = (round / 8) as u32 % self.windows + 1;
            let on = (round / 8).is_multiple_of(2);
            let at = on
                .then(|| {
                    let revision = self.ui.revision(window(n))?;
                    let frame = revision.layout().get(NodeId(HOVERED[0]))?.frame;
                    Some(UiPoint::new(
                        frame.left() + frame.width() / 2.0,
                        frame.top() + frame.height() / 2.0,
                    ))
                })
                .flatten();
            self.ui.pointer_motion(window(n), at.map(Into::into));
        }
    }

    /// Loops until every window shows a revision of its tree and three loops in a row
    /// did no UI work and left none (every shape asked for came and was laid out with).
    fn until_measured(&mut self, cpu: &Rc<dyn CpuTime>) {
        let mut quiet = 0;
        for _ in 0..5000 {
            let looped = self.one_loop(cpu);
            let shown = (1..=self.windows).all(|n| {
                self.ui
                    .revision(window(n))
                    .is_some_and(|r| r.tree().len() == self.nodes)
            });
            quiet = if shown && looped.spent.units == 0 && !looped.busy {
                quiet + 1
            } else {
                0
            };
            if quiet == 3 {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the windows never settled on measured trees");
    }
}

/// Window `n`'s size before loop `round`.
fn size(round: usize, n: u32) -> WindowSize {
    WindowSize {
        width: 800 + ((round as u32 + n) % 3),
        height: HEIGHT,
    }
}

/// The trees the measurement's windows draw, by name: the largest tree a host may declare in
/// each dress (built on the worker), and the largest the loop lays out itself (CX1-7).
fn configurations() -> Vec<(String, koke_ui::Tree)> {
    Dress::ALL
        .into_iter()
        .map(|dress| {
            (
                format!("largest tree ({MAX_NODES} nodes, {dress:?})"),
                largest(dress),
            )
        })
        .chain([
            (
                format!(
                    "largest loop tree ({} nodes, cost {})",
                    largest_loop_tree().len(),
                    koke_ui::presence(&largest_loop_tree(), DRAWN).cost
                ),
                largest_loop_tree(),
            ),
            (
                "the old loop tree (256 nodes, cost 749; on the worker since J-5994)".to_owned(),
                old_loop_tree(),
            ),
            (
                format!(
                    "chains of 7 at the loop's bound ({} nodes, cost {})",
                    chains_of_seven_at_the_bound().len(),
                    koke_ui::presence(&chains_of_seven_at_the_bound(), DRAWN).cost
                ),
                chains_of_seven_at_the_bound(),
            ),
        ])
        .collect()
}

/// `loops` loops of `windows` windows of `tree`, on real measures and a UI clock of `cpu`, from
/// their first loop (the measures' diffs flow while the shapes come).
fn measure(
    tree: koke_ui::Tree,
    windows: u32,
    loops: usize,
    cpu: &Rc<dyn CpuTime>,
) -> (Report, Rig) {
    let mut rig = Rig::new(tree, windows);
    let (mut all, mut cold, mut measured) = (
        Population::default(),
        Population::default(),
        Population::default(),
    );
    let (mut estimated, mut published) = (0, 0);
    let mut counts = UnitCounts::default();
    let mut longest: Option<(usize, Spent)> = None;
    let mut overran: Option<(usize, Spent)> = None;
    let (mut first, mut deferred) = (Vec::new(), 0);
    let mut waited = vec![0usize; windows as usize];
    let mut landed_within = 0;
    let mut revisions = vec![None; windows as usize];
    let mut same = vec![0usize; windows as usize];
    let mut renewed_within = 0;
    for round in 0..loops {
        rig.churn(round);
        let Looped {
            spent,
            estimated_runs: runs,
            published: shown,
            ..
        } = rig.one_loop(cpu);
        estimated += runs;
        published += shown;
        counts.install += spent.counts.install;
        counts.layout += spent.counts.layout;
        counts.publication += spent.counts.publication;
        deferred += spent.deferred;
        if first.len() < FIRST {
            first.push(spent.used);
        }
        if spent.units > 0 {
            all.add(&spent);
            let of: &mut Population = if runs > 0 { &mut cold } else { &mut measured };
            of.add(&spent);
            if spent.overran.is_none() {
                if longest.is_none_or(|(_, l)| spent.used > l.used) {
                    longest = Some((round, spent));
                }
            } else if overran.is_none_or(|(_, o)| spent.overran > o.overran) {
                overran = Some((round, spent));
            }
        }
        for n in 1..=windows {
            let k = n as usize - 1;
            let sized = rig
                .ui
                .revision(window(n))
                .is_some_and(|r| r.layout().window() == size(round, n));
            waited[k] = if sized { 0 } else { waited[k] + 1 };
            landed_within = landed_within.max(waited[k] + 1);
            let now = rig.ui.revision(window(n)).map(|r| r.id());
            same[k] = if now == revisions[k] { same[k] + 1 } else { 0 };
            revisions[k] = now;
            renewed_within = renewed_within.max(same[k] + 1);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    for population in [&mut all, &mut cold, &mut measured] {
        population.sort();
    }
    let converged = rig.until_sized(cpu);
    let notes = rig.texts.notes;
    (
        Report {
            all,
            cold,
            measured,
            estimated,
            counts,
            published,
            converged,
            notes,
            longest,
            overran,
            first,
            deferred,
            landed_within,
            renewed_within,
        },
        rig,
    )
}

#[test]
fn the_real_measure_loops_end_on_the_tree_the_main_loop_s_measure_lays_out() {
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    let (report, mut rig) = measure(largest(Dress::Cased), 1, CHECKED_LOOPS, &cpu);
    assert!(!report.all.ui.is_empty(), "{report:?}");
    rig.until_measured(&cpu);
    assert!(
        rig.texts.notes > 0,
        "the measures' diffs went to the worker"
    );
    let shown = rig.ui.revision(window(1)).expect("decorated").clone();
    let measure = rig.texts.service.measure();
    let main = crate::app::ui::layouts::job::RevisionJob::new(
        Arc::clone(shown.tree_arc()),
        koke_ui::Combination(shown.combination()),
        rig.ui.pointer_state(window(1)).expect("mapped"),
        crate::app::ui::entity::OwnedFacts {
            title: "t".into(),
            app_id: "foot".into(),
            ..Default::default()
        },
        shown.layout().window(),
        None,
    )
    .build(
        &measure,
        &mut crate::app::ui::windows::kept::KeptSelections::default(),
    );
    assert!(measure.into_inexact().is_empty(), "every run measured");
    assert_eq!(
        shown.layout(),
        &main.built.layout,
        "as the main loop's real measure lays it out"
    );
}

/// CX1-7: the configurations hold the largest tree the loop lays out itself, and its loops lay
/// it out on the main loop's thread with the real measure.
#[test]
fn the_real_measure_configurations_lay_a_tree_out_on_the_main_loop() {
    use crate::app::ui::revision::RevisionAudit;
    use crate::app::ui::revision::audit::{On, Work};

    let audit = RevisionAudit::begin();
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    let (_, tree) = configurations()
        .into_iter()
        .find(|(_, tree)| koke_ui::presence(tree, DRAWN).place == koke_ui::Place::Frame)
        .expect("a tree the loop lays out");
    let (report, _) = measure(tree, 1, CHECKED_LOOPS, &cpu);
    assert!(!report.all.ui.is_empty(), "{report:?}");
    assert!(
        audit.did(Work::Layout, On::Loop, On::Loop) > 0,
        "laid out on the loop"
    );
    assert_eq!(audit.loop_worked_worker_trees(), 0);
}

/// Why a run's UI clock exceptions, over all its configurations together, are over (none: they
/// are not): more than [`EXCEPTIONS_ALLOWED`] (J-6056 reads them a run's, not each
/// configuration's).
fn run_exceptions_over(exceptions: usize) -> Option<String> {
    (exceptions > EXCEPTIONS_ALLOWED).then(|| {
        format!("{exceptions} UI clock exceptions in the run, over {EXCEPTIONS_ALLOWED} (J-6056)")
    })
}

/// The installs and the publication of the largest tree on real measures within C16's share of
/// the loop, on the UI clock, with no UI clock exception among its loops (each exception printed
/// with its unit's length: J-5987; T3-1: J-5552's exception, the 256-node loop layout under U5's
/// line, is gone with the bound of 384).
#[test]
#[ignore = "a measurement: run in a release build (m7-plan C16-6, J-5553)"]
fn installs_and_publications_on_real_measures_stay_within_the_loop_s_ui_share() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    let mut over = Vec::new();
    let mut invalid = Vec::new();
    let mut exceptions = Vec::new();
    // The run's exceptions, every configuration's together (J-6056).
    let mut run_exceptions = 0;
    for (name, tree) in configurations() {
        let place = koke_ui::presence(&tree, DRAWN).place;
        for windows in [1, MANY] {
            let (report, _) = measure(tree.clone(), windows, LOOPS, &cpu);
            println!(
                "real measures, {name}, {windows} windows, {LOOPS} loops ({} notes to the \
                 worker): every loop with UI work {}",
                report.notes,
                report.all.line()
            );
            if let Some((round, spent)) = &report.longest {
                println!("  longest: loop {round}, {}", parts(spent));
            }
            if let Some((round, spent)) = &report.overran {
                println!(
                    "  longest exception: loop {round}, its unit {:?}, {}",
                    spent.overran.unwrap_or_default(),
                    parts(spent)
                );
            }
            let first: Vec<String> = report.first.iter().map(|d| us(*d)).collect();
            println!(
                "  first loops (us): {}; {} units waited for their estimate; a window's layout \
                 landed within {} loops; a window got a new revision within {} loops",
                first.join(", "),
                report.deferred,
                report.landed_within,
                report.renewed_within
            );
            exceptions.push(format!(
                "{name} x{windows}: {} (longest unit {:?})",
                report.all.overran.len(),
                report.all.overran.last().copied().unwrap_or_default()
            ));
            println!(
                "  cold (runs estimated): {}; every run measured: {}",
                report.cold.line(),
                report.measured.line()
            );
            println!(
                "  {} runs estimated; units: {} installs, {} layouts, {} publications ({} windows); \
                 every window showed its last size {:?} loops after the measured ones",
                report.estimated,
                report.counts.install,
                report.counts.layout,
                report.counts.publication,
                report.published,
                report.converged
            );
            if let Some(why) = report.invalid(place) {
                invalid.push(format!("{name} x{windows}: {why}"));
            }
            run_exceptions += report.all.overran.len();
            if let Some(why) = report.all.over() {
                over.push(format!("{name} x{windows}: {why}"));
            }
        }
    }
    if let Some(why) = run_exceptions_over(run_exceptions) {
        over.push(why);
    }
    println!("UI clock exceptions per configuration (each one's longest unit; J-5987):");
    for line in &exceptions {
        println!("  {line}");
    }
    assert!(
        invalid.is_empty(),
        "runs that measured not what they say: {invalid:?}"
    );
    assert!(
        over.is_empty(),
        "the installs' and publication's share: {over:?}"
    );
}

/// T3-1: the line reads the exceptions too: loops within the share more of whose units overran
/// it than allowed, or one past J-5552's line, are over, as are no loops to read.
#[test]
fn the_line_fails_an_exception_and_an_empty_population() {
    let population = |plain: Vec<Duration>, overran: Vec<Duration>| Population {
        ui: plain.iter().chain(&overran).copied().collect(),
        plain,
        overran,
    };
    let within = vec![Duration::from_micros(300); 10];
    assert_eq!(population(within.clone(), Vec::new()).over(), None);
    assert_eq!(
        population(within.clone(), vec![Duration::from_micros(732)]).over(),
        None,
        "one exception within its line"
    );
    assert!(
        population(within.clone(), vec![Duration::from_micros(4400)])
            .over()
            .is_some()
    );
    assert!(
        population(within, vec![Duration::from_micros(510); 2])
            .over()
            .is_some()
    );
    assert!(population(Vec::new(), Vec::new()).over().is_some());
}

/// Each tree the loop lays out among the configurations, its insets its own (the chains of 7 at
/// the bound: 8 on each side), is published and ends on its last size in the rig, as the app
/// maps its windows sized for their decoration (L1-2's configuration).
#[test]
fn the_loop_s_configurations_publish_and_end_on_their_last_size() {
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    for (name, tree) in configurations()
        .into_iter()
        .filter(|(_, tree)| koke_ui::presence(tree, DRAWN).place == koke_ui::Place::Frame)
    {
        let (report, _) = measure(tree, 1, CHECKED_LOOPS, &cpu);
        assert_eq!(report.invalid(koke_ui::Place::Frame), None, "{name}");
    }
}

/// J-6056: the run's exceptions are counted together: one in the whole run passes, two in two
/// configurations (each within its own count) do not.
#[test]
fn a_run_holds_its_exceptions_to_one_over_all_its_configurations() {
    assert_eq!(run_exceptions_over(0), None);
    assert_eq!(run_exceptions_over(EXCEPTIONS_ALLOWED), None);
    assert!(run_exceptions_over(EXCEPTIONS_ALLOWED + 1).is_some());
}
