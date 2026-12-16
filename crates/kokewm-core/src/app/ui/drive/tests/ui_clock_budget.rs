// SPDX-License-Identifier: GPL-3.0-or-later
//! The combined measurement of the main loop's shares (m7-plan 4.11, C16-6; J-5552), its UI
//! part: the installs of the layout worker's results, the loop's layouts and the publication
//! (`State::run_decorations` and `decoration_published`), in one loop of the fixture's, on the
//! real UI clock (the main thread's CPU from the decorations' start, J-5688), read loop by loop
//! (`State::decoration_clock_last`). The windows draw the largest tree a host may declare
//! (kokeWM's own tree here, built on the real worker) in each of the four dresses, the largest
//! tree the loop lays out itself (three deep, as large as the loop's bounds let in: derived from
//! them; its texts measured by the fixture's fixed advance), and, as a record row, the loop tree
//! of the bound before J-5994 (256 nodes, cost 749), which the worker builds since; one window and
//! eight; every loop resizes every window (a client's new buffer), every 8 loops the pointer
//! moves onto a window's hovered leaf or off it, and every 16 loops a window asks to be
//! maximized or restored (its configure acknowledged with the next buffer).
//!
//! The effects' evaluation, the simulations' catch-up and the overview join the same loop as
//! [`LoopShare`]s: each is measured on the main thread's CPU after the decorations' work and
//! its forced rests are counted (allowed results, not failures: J-5552). F's 'frame' share, an
//! output's `State::scene_at` (where all three run), and the combined scenario it runs in are
//! `super::loop_budget`'s; this module's measurement runs none.
//!
//! The fixture draws no frame: after each loop the draw path's exchange with the text worker
//! runs alone (`State::exchange_decoration_texts`, out of the measured time), so that the
//! worker's builds measure the shapes that came, as in a session (the bundled test fonts).
//!
//! In any build, a few loops of one window run and read the clock. The measurement (release)
//! reports each configuration's p99, longest and median UI time of the loops that did UI work,
//! the UI clock's exceptions and the forced rests, and holds the p99 and the longest of the
//! loops that are no exception to C16's share ([`UI_SHARE`], 500 µs; 4.11's gate line; J-5552
//! counts and records an exception). It reports too the longest of those loops by its index
//! and its parts (the installs', the layouts' and the publication's own time, the work before
//! the units: `ui_clock::Parts`), the process's first loops, the units that waited for their
//! estimate (J-5816 (a)) and within how many loops a window's layout for its new size landed at
//! most (a window that shows its decoration of another size waits), within how many loops a
//! window got a new revision, and the exception whose unit took longest, by its index and its
//! parts; after every configuration, each one's exceptions and its longest unit, of its
//! measured loops and of its first build (J-5987, J-6011). Each configuration's measured loops,
//! its first build and two redeclarations of kokeWM's own tree (Styled to Crowded, and Crowded
//! to an equal Crowded made anew; one window and eight; L1-1) are held to the share with no UI
//! clock exception (T3-1, T3-2). A
//! warm-up stage runs first, the first configuration's loops in a process of its own:
//! it is reported as its own rows, measured and held to the share as any other (J-5878: the
//! process's first loops are no cold exception). Each configuration's loops before the
//! measured ones, from the first window's map until every window shows its tree (the first
//! build), run on the measured UI clock too and are reported as their own rows; the warm-up's,
//! the process's first loops, are held to the share (J-5920). Each run counts its units of each kind and, after its loops,
//! resizes every window once more and waits for each to show its last size: a run with no
//! publication, no install of a worker's tree (or layout of the loop's) or a window that never
//! showed its last size measured request loops only, and fails the measurement (CX1-2).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_ui::limits::{MAX_NODES, SYNC_LAYOUT_NODES};
use koke_ui::{NodeId, UiPoint};
use rustix::time::{ClockId, clock_gettime};

use super::{ssd_toplevel, white};
use crate::app::State;
use crate::app::ui::test_support::largest::{
    DRAWN, Dress, HOVERED, chains_of_seven_at_the_bound, largest, largest_loop_tree, old_loop_tree,
};
use crate::app::ui::ui_clock::{Spent, ThreadCpu, UI_SHARE, UnitCounts};
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// The loops measured a configuration.
const LOOPS: usize = 400;
/// The UI clock's exceptions a run's loops may hold (T3-1: a one-off cold unit; quiet runs of
/// tools 7 and 8 showed at most one a run), each at most [`EXCEPTION_LINE`]; a run counts every
/// configuration's together ([`run_exceptions_over`]).
const EXCEPTIONS_ALLOWED: u64 = 1;
/// The longest an exception's unit may take: J-5552's own line for it (U5's 870 µs).
const EXCEPTION_LINE: Duration = Duration::from_micros(870);
/// The loops of the check that runs in any build.
const CHECKED_LOOPS: usize = 12;
/// The windows of the configurations that take several.
const MANY: usize = 8;

fn thread_cpu() -> Duration {
    let t = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// Another share of the main loop measured in the same loop as the UI's (4.11's combined
/// measurement): the effects' evaluation (CP-M7-2), the simulations' catch-up (CP-M7-3), the
/// overview (CP-M7-4), which F measures together as each output's frame
/// (`super::loop_budget::FrameShare`).
pub(crate) trait LoopShare {
    /// Its name in the report.
    fn name(&self) -> &'static str;
    /// Runs its part of a loop on `state`, after the decorations' work: how many windows it
    /// sent to a forced rest (4.5's; counted, not failed).
    fn run(&mut self, state: &mut State) -> usize;
}

/// What one configuration's loops took.
#[derive(Debug)]
struct Report {
    /// The UI clock's reading of each loop that did UI work, sorted.
    ui: Vec<Duration>,
    /// Those of the loops that are not the UI clock's exceptions, sorted (J-5552: an exception
    /// is counted and recorded, not held to the share).
    plain: Vec<Duration>,
    /// Each share's main-thread CPU of every loop, by name, sorted.
    shares: Vec<(&'static str, Vec<Duration>)>,
    /// The loops where one unit alone took more than the UI share.
    exceptions: u64,
    /// The forced rests the shares counted.
    rests: usize,
    /// The longest of the loops that are no exception: its index and what it took.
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
    /// loops a window resized every loop got a new layout (the resizes' three widths recur, so
    /// that [`Self::landed_within`] also counts a window whose width came back to the one shown).
    renewed_within: usize,
    /// The units the loops ran of each kind (CX1-2: a run whose windows took no result measured
    /// request loops only).
    counts: UnitCounts,
    /// The loops after the measured ones, without a change, until every window showed its last
    /// size (none: not within [`SETTLE_LOOPS`]).
    converged: Option<usize>,
    /// The loops before the measured ones, from the first window's map until every window
    /// showed its tree ([`Windows::build`]), in order.
    build: Vec<Spent>,
}

/// The most loops a configuration waits after its measured loops for every window to show its
/// last size.
const SETTLE_LOOPS: usize = 5000;
/// The width of the windows' last size: none of the loops' (64 to 66).
const LAST_WIDTH: i32 = 72;

/// What the loops before the measured ones took ([`Report::build`]).
struct BuildLoops {
    /// Those that did UI work.
    ui: usize,
    /// Those of them that are the UI clock's exceptions.
    exceptions: usize,
    /// The p99 of those that are no exception.
    p99: Duration,
    /// The longest of those that are no exception: its index and what it took.
    longest: Option<(usize, Spent)>,
    /// The exception whose unit took longest: its index and what it took.
    overran: Option<(usize, Spent)>,
}

impl BuildLoops {
    /// What `loops` took, in order.
    fn of(loops: &[Spent]) -> Self {
        let worked: Vec<(usize, Spent)> = loops
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, s)| s.units > 0)
            .collect();
        let mut plain: Vec<Duration> = worked
            .iter()
            .filter(|(_, s)| s.overran.is_none())
            .map(|(_, s)| s.used)
            .collect();
        plain.sort_unstable();
        BuildLoops {
            ui: worked.len(),
            exceptions: worked.iter().filter(|(_, s)| s.overran.is_some()).count(),
            p99: quantiles(&plain).1,
            longest: worked
                .iter()
                .filter(|(_, s)| s.overran.is_none())
                .max_by_key(|(_, s)| s.used)
                .copied(),
            overran: worked
                .iter()
                .filter(|(_, s)| s.overran.is_some())
                .max_by_key(|(_, s)| s.overran)
                .copied(),
        }
    }

    /// Why these loops are over C16's share (none: they are not): more exceptions than
    /// [`EXCEPTIONS_ALLOWED`] or one past [`EXCEPTION_LINE`] (L1-1, T3-2: a first build's or a
    /// redeclaration's unit of several ms no longer hides as one), or a p99 or longest of the
    /// others past [`UI_SHARE`].
    fn over(&self) -> Option<String> {
        let longest = self.longest.map_or(Duration::ZERO, |(_, s)| s.used);
        let unit = self.overran.and_then(|(_, s)| s.overran);
        let excepted =
            self.exceptions as u64 > EXCEPTIONS_ALLOWED || unit.is_some_and(|u| u > EXCEPTION_LINE);
        (excepted || self.p99 > UI_SHARE || longest > UI_SHARE).then(|| {
            format!(
                "p99 {:?}, longest {longest:?}, {} exceptions (longest unit {unit:?}) over {UI_SHARE:?}",
                self.p99, self.exceptions
            )
        })
    }
}

/// Why a run's UI clock exceptions, over all its configurations' measured loops, first builds and
/// redeclarations together, are over (none: they are not): more than [`EXCEPTIONS_ALLOWED`]
/// (J-6056 reads them a run's, not each configuration's).
fn run_exceptions_over(exceptions: u64) -> Option<String> {
    (exceptions > EXCEPTIONS_ALLOWED).then(|| {
        format!("{exceptions} UI clock exceptions in the run, over {EXCEPTIONS_ALLOWED} (J-6056)")
    })
}

impl Report {
    /// What its loops before the measured ones took.
    fn build_loops(&self) -> BuildLoops {
        BuildLoops::of(&self.build)
    }

    /// Why its measured loops are over C16's share (none: they are not): the p99 or longest of
    /// the loops that are no exception past [`UI_SHARE`], more exceptions than
    /// [`EXCEPTIONS_ALLOWED`] or one past [`EXCEPTION_LINE`] (T3-1), or no such loop at all (its
    /// quantiles would read zero).
    fn over(&self) -> Option<String> {
        let (_, p99, longest) = quantiles(&self.plain);
        let unit = self.overran.and_then(|(_, s)| s.overran);
        let excepted =
            self.exceptions > EXCEPTIONS_ALLOWED || unit.is_some_and(|u| u > EXCEPTION_LINE);
        (self.plain.is_empty() || excepted || p99 > UI_SHARE || longest > UI_SHARE).then(|| {
            format!(
                "p99 {p99:?}, longest {longest:?} of {} loops, {} exceptions (longest unit \
                     {unit:?}) over {UI_SHARE:?}",
                self.plain.len(),
                self.exceptions
            )
        })
    }

    /// Its configuration's line of the exceptions' summary: those of its measured loops and of
    /// its first build, each with its longest unit (J-5987).
    fn exceptions_line(&self, name: &str, windows: usize) -> String {
        let built = self.build_loops();
        format!(
            "{name} x{windows}: {} (longest unit {:?}); first build: {} (longest unit {:?})",
            self.exceptions,
            self.overran
                .and_then(|(_, s)| s.overran)
                .unwrap_or_default(),
            built.exceptions,
            built
                .overran
                .and_then(|(_, s)| s.overran)
                .unwrap_or_default()
        )
    }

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

/// The first loops a report shows.
const FIRST: usize = 6;

fn us(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64() * 1e6)
}

/// A loop's UI time and its parts, in µs.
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

/// The windows and the client of a fixture whose windows draw `tree` as kokeWM's own.
struct Windows {
    fixture: Fixture,
    client: TestClient,
    toplevels: Vec<ClientToplevel>,
    ids: Vec<WindowId>,
    /// The nodes of the tree the windows draw.
    nodes: usize,
    /// The loops from the first window's map until every window showed its tree, on the UI
    /// clock of `cpu` ([`Self::new`]): the process's first loops for the first fixture.
    build: Vec<Spent>,
}

impl Windows {
    /// `windows` windows drawing `tree`, mapped and built on a UI clock of `cpu`, each loop
    /// from the first map on read ([`Self::build`]).
    fn new(
        tree: koke_ui::Tree,
        windows: usize,
        cpu: Rc<dyn crate::app::ui::ui_clock::CpuTime>,
    ) -> Self {
        let nodes = tree.len();
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().set_decoration_cpu(cpu);
        fixture.state_mut().record_decoration_loops();
        fixture.state_mut().set_own_decoration(Some(Arc::new(tree)));
        let mut client = fixture.connect().expect("a client");
        let mut toplevels = Vec::new();
        for _ in 0..windows {
            let toplevel = ssd_toplevel(&mut client, "t");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            client
                .ack_configure_and_attach_shm(toplevel, white(64, 48))
                .expect("mapped");
            fixture.settle(&mut [&mut client]).expect("settled");
            toplevels.push(toplevel);
        }
        let ids = fixture.state().windows().iter().map(|(id, _)| id).collect();
        let mut windows = Self {
            fixture,
            client,
            toplevels,
            ids,
            nodes,
            build: Vec::new(),
        };
        windows.until_built();
        windows.build = windows.fixture.state_mut().take_decoration_loops();
        windows
    }

    /// One loop of the fixture's.
    fn one_loop(&mut self) {
        let mut rounds = 0;
        self.fixture
            .pump_until(&mut [&mut self.client], |_, _| {
                rounds += 1;
                rounds > 1
            })
            .expect("a loop");
    }

    /// The draw path's exchange with the text worker after a loop (no frame is drawn here):
    /// the shapes the worker's builds estimated come, as in a session.
    fn exchange_texts(&mut self) {
        self.fixture.state_mut().exchange_decoration_texts();
    }

    /// Loops until every window shows a revision of its tree.
    fn until_built(&mut self) {
        for _ in 0..5000 {
            let state = self.fixture.state();
            let built = self.ids.iter().all(|id| {
                state
                    .decoration_revision(*id)
                    .is_some_and(|r| r.tree().len() == self.nodes)
            });
            if built {
                return;
            }
            self.one_loop();
            self.exchange_texts();
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("the windows never showed their tree");
    }

    /// Resizes every window once more, to a size the loops never gave it, then loops without a
    /// change until every window shows its decoration laid out for its size: after how many
    /// loops (none: not within [`SETTLE_LOOPS`]).
    fn until_sized(&mut self) -> Option<usize> {
        for toplevel in &self.toplevels {
            let buffer = white(LAST_WIDTH, 48);
            if self.client.is_configured(*toplevel) {
                self.client.ack_configure_and_attach_shm(*toplevel, buffer)
            } else {
                self.client.attach_shm(*toplevel, buffer).map(drop)
            }
            .expect("the last resize");
        }
        for round in 0..SETTLE_LOOPS {
            if self.ids.iter().all(|id| self.shows_its_size(*id)) {
                return Some(round);
            }
            self.one_loop();
            self.exchange_texts();
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// Before loop `round`: every window resized (its configure acknowledged, if one came),
    /// a window asked to be maximized or restored every 16 loops, the pointer onto a window's
    /// hovered leaf or off it every 8 loops.
    fn churn(&mut self, round: usize) {
        let n = self.toplevels.len();
        for (k, toplevel) in self.toplevels.iter().enumerate() {
            let width = 64 + ((round + k) % 3) as i32;
            if self.client.is_configured(*toplevel) {
                self.client
                    .ack_configure_and_attach_shm(*toplevel, white(width, 48))
                    .expect("a configure acknowledged");
            } else {
                self.client
                    .attach_shm(*toplevel, white(width, 48))
                    .expect("a resize");
            }
        }
        let which = (round / 16) % n;
        match round % 16 {
            4 => self.client.set_maximized(self.toplevels[which]),
            12 => self.client.unset_maximized(self.toplevels[which]),
            _ => Ok(()),
        }
        .expect("a state asked for");
        if round.is_multiple_of(8) {
            let id = self.ids[(round / 8) % n];
            let on = (round / 8).is_multiple_of(2);
            let at = on.then(|| self.on_the_leaf(id)).flatten();
            self.fixture.state_mut().hover_decoration_at(id, at);
        }
    }

    /// Whether window `id` shows its decoration laid out for its size now.
    fn shows_its_size(&self, id: WindowId) -> bool {
        let state = self.fixture.state();
        let (Some(revision), Some(record)) =
            (state.decoration_revision(id), state.windows().get(id))
        else {
            return false;
        };
        let width = crate::app::windows::geometry_size(record.window())
            .w()
            .round();
        f64::from(revision.layout().window().width) == width
    }

    /// The middle of the hovered leaf in window `id`'s revision.
    fn on_the_leaf(&self, id: WindowId) -> Option<UiPoint> {
        let revision = self.fixture.state().decoration_revision(id)?;
        let frame = revision.layout().get(NodeId(HOVERED[0]))?.frame;
        Some(UiPoint::new(
            frame.left() + frame.width() / 2.0,
            frame.top() + frame.height() / 2.0,
        ))
    }
}

/// The trees the measurement's windows draw, by name: the largest tree a host may declare in
/// each dress (built on the worker), and the largest the loop lays out itself.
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

/// The redeclarations measured (L1-1): kokeWM's own tree switched from one dress to another, and
/// to an equal tree made anew (a hot reload or a theme's change declares a new tree).
fn redeclarations() -> Vec<(String, koke_ui::Tree, koke_ui::Tree)> {
    vec![
        (
            format!("largest tree ({MAX_NODES} nodes) Styled to Crowded"),
            largest(Dress::Styled),
            largest(Dress::Crowded),
        ),
        (
            format!("largest tree ({MAX_NODES} nodes) Crowded to an equal new Crowded"),
            largest(Dress::Crowded),
            largest(Dress::Crowded),
        ),
    ]
}

/// The loops on the real UI clock from `to`'s declaration as kokeWM's own tree until each of
/// `windows` windows, built on `from` and settled, shows it (no resize in between).
fn redeclare(from: koke_ui::Tree, to: koke_ui::Tree, windows: usize) -> Vec<Spent> {
    let mut w = Windows::new(from, windows, Rc::new(ThreadCpu));
    for _ in 0..16 {
        w.one_loop();
        w.exchange_texts();
        std::thread::sleep(Duration::from_millis(1));
    }
    let to = Arc::new(to);
    let at = Arc::as_ptr(&to);
    let _ = w.fixture.state_mut().take_decoration_loops();
    w.fixture.state_mut().set_own_decoration(Some(to));
    for _ in 0..5000 {
        let state = w.fixture.state();
        let shown = w.ids.iter().all(|id| {
            state
                .decoration_revision(*id)
                .is_some_and(|r| std::ptr::eq(r.tree(), at))
        });
        if shown {
            return w.fixture.state_mut().take_decoration_loops();
        }
        w.one_loop();
        w.exchange_texts();
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the windows never showed the redeclared tree");
}

/// Prints the loops `loops` of `name` (a redeclaration's), `built` read of them.
fn print_loops(name: &str, loops: &[Spent], built: &BuildLoops) {
    println!(
        "UI clock, {name}: {} loops, {} with UI work, {} UI clock exceptions; no exception: p99 \
         {:?}, longest {:?}",
        loops.len(),
        built.ui,
        built.exceptions,
        built.p99,
        built.longest.map(|(_, s)| s.used)
    );
    if let Some((round, spent)) = &built.longest {
        println!("  longest: loop {round}, {}", parts(spent));
    }
    if let Some((round, spent)) = &built.overran {
        println!(
            "  longest exception: loop {round}, its unit {:?}, {}",
            spent.overran.unwrap_or_default(),
            parts(spent)
        );
    }
}

/// `loops` loops of `windows` windows of `tree`, on the real UI clock, with `shares` in the same
/// loops.
fn measure(
    tree: koke_ui::Tree,
    windows: usize,
    loops: usize,
    shares: &mut [&mut dyn LoopShare],
) -> Report {
    measure_on(tree, windows, loops, shares, Rc::new(ThreadCpu))
}

/// [`measure`] on a UI clock of `cpu`.
fn measure_on(
    tree: koke_ui::Tree,
    windows: usize,
    loops: usize,
    shares: &mut [&mut dyn LoopShare],
    cpu: Rc<dyn crate::app::ui::ui_clock::CpuTime>,
) -> Report {
    let mut w = Windows::new(tree, windows, cpu);
    let build = std::mem::take(&mut w.build);
    let exceptions = w.fixture.state().decoration_clock_exceptions();
    let mut ui = Vec::with_capacity(loops);
    let mut plain = Vec::with_capacity(loops);
    let mut taken: Vec<Vec<Duration>> = shares.iter().map(|_| Vec::new()).collect();
    let mut rests = 0;
    let mut longest: Option<(usize, Spent)> = None;
    let mut overran: Option<(usize, Spent)> = None;
    let mut first = Vec::new();
    let mut deferred = 0;
    let mut waited = vec![0usize; w.ids.len()];
    let mut landed_within = 0;
    let mut shown: Vec<Option<crate::app::ui::revision::UiRevisionId>> = vec![None; w.ids.len()];
    let mut same = vec![0usize; w.ids.len()];
    let mut renewed_within = 0;
    let mut counts = UnitCounts::default();
    for round in 0..loops {
        w.churn(round);
        w.one_loop();
        let spent = w
            .fixture
            .state()
            .decoration_clock_last()
            .expect("a loop ran");
        if first.len() < FIRST {
            first.push(spent.used);
        }
        deferred += spent.deferred;
        counts.install += spent.counts.install;
        counts.layout += spent.counts.layout;
        counts.publication += spent.counts.publication;
        if spent.units > 0 {
            ui.push(spent.used);
            if spent.overran.is_none() {
                plain.push(spent.used);
                if longest.is_none_or(|(_, l)| spent.used > l.used) {
                    longest = Some((round, spent));
                }
            } else if overran.is_none_or(|(_, o)| spent.overran > o.overran) {
                overran = Some((round, spent));
            }
        }
        for (k, id) in w.ids.iter().enumerate() {
            waited[k] = if w.shows_its_size(*id) {
                0
            } else {
                waited[k] + 1
            };
            landed_within = landed_within.max(waited[k] + 1);
            let now = w.fixture.state().decoration_revision(*id).map(|r| r.id());
            same[k] = if now == shown[k] { same[k] + 1 } else { 0 };
            shown[k] = now;
            renewed_within = renewed_within.max(same[k] + 1);
        }
        for (share, taken) in shares.iter_mut().zip(&mut taken) {
            let start = thread_cpu();
            rests += share.run(w.fixture.state_mut());
            taken.push(thread_cpu() - start);
        }
        w.exchange_texts();
        // About a 144 Hz frame's pace for the worker's builds (out of the measured time).
        std::thread::sleep(Duration::from_millis(1));
    }
    let exceptions = w.fixture.state().decoration_clock_exceptions() - exceptions;
    let converged = w.until_sized();
    ui.sort_unstable();
    plain.sort_unstable();
    assert_eq!(
        exceptions,
        (ui.len() - plain.len()) as u64,
        "each loop whose one unit overran counted once"
    );
    let shares = shares
        .iter()
        .zip(taken)
        .map(|(share, mut taken)| {
            taken.sort_unstable();
            (share.name(), taken)
        })
        .collect();
    Report {
        ui,
        plain,
        shares,
        exceptions,
        rests,
        longest,
        overran,
        first,
        deferred,
        landed_within,
        renewed_within,
        counts,
        converged,
        build,
    }
}

/// Prints `report` of `windows` windows of `name`: what its loops took (the module's report).
fn print(name: &str, windows: usize, report: &Report) {
    let (median, p99, longest) = quantiles(&report.plain);
    let (all_median, all_p99, all_longest) = quantiles(&report.ui);
    println!(
        "UI clock, {name}, {windows} windows, {LOOPS} loops ({} with UI work): p99 {p99:?}, \
         longest {longest:?}, median {median:?} of the {} that are no exception; {} UI clock \
         exceptions (every loop: p99 {all_p99:?}, longest {all_longest:?}, median \
         {all_median:?}), {} forced rests",
        report.ui.len(),
        report.plain.len(),
        report.exceptions,
        report.rests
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
        "  first loops (us): {}; {} units waited for their estimate; a window's layout landed \
         within {} loops; a window got a new revision within {} loops",
        first.join(", "),
        report.deferred,
        report.landed_within,
        report.renewed_within
    );
    println!(
        "  units: {} installs, {} layouts, {} publications; every window showed its last size \
         {:?} loops after the measured ones",
        report.counts.install, report.counts.layout, report.counts.publication, report.converged
    );
    let built = report.build_loops();
    println!(
        "  the windows' first build (before the measured loops, from the first map): {} loops, \
         {} with UI work, {} UI clock exceptions; no exception: p99 {:?}, longest {:?}",
        report.build.len(),
        built.ui,
        built.exceptions,
        built.p99,
        built.longest.map(|(_, s)| s.used)
    );
    if let Some((round, spent)) = &built.longest {
        println!("    longest: build loop {round}, {}", parts(spent));
    }
    if let Some((round, spent)) = &built.overran {
        println!(
            "    longest exception: build loop {round}, its unit {:?}, {}",
            spent.overran.unwrap_or_default(),
            parts(spent)
        );
    }
    let first: Vec<String> = report
        .build
        .iter()
        .take(FIRST)
        .map(|s| us(s.used))
        .collect();
    println!("    first build loops (us): {}", first.join(", "));
    for (name, taken) in &report.shares {
        let (median, p99, longest) = quantiles(taken);
        println!("  {name}: p99 {p99:?}, longest {longest:?}, median {median:?}");
    }
}

#[test]
fn the_ui_clock_measurement_runs_its_loops_and_reads_the_clock() {
    let report = measure(largest(Dress::Bare), 1, CHECKED_LOOPS, &mut []);
    assert!(!report.ui.is_empty(), "loops that did UI work: {report:?}");
    assert!(report.ui.iter().all(|t| *t > Duration::ZERO));
    assert!(report.shares.is_empty());
    assert_eq!(report.rests, 0);
}

/// The process's first loops are measured (J-5878's warm-up, J-5899): the loops that map the
/// windows and build their first decorations run on the measured UI clock and are read loop by
/// loop, the loop tree's first layout and the worker tree's first install and publication among
/// them.
#[test]
fn the_loops_that_build_the_first_decorations_are_read_on_the_measured_clock() {
    let layouts: fn(UnitCounts) -> usize = |c| c.layout;
    let installs: fn(UnitCounts) -> usize = |c| c.install;
    for (tree, built) in [
        (largest_loop_tree(), layouts),
        (largest(Dress::Bare), installs),
    ] {
        let w = Windows::new(tree, 1, Rc::new(ThreadCpu));
        let ran: Vec<&Spent> = w.build.iter().filter(|s| s.units > 0).collect();
        assert!(
            ran.iter()
                .any(|s| built(s.counts) > 0 && s.used > Duration::ZERO),
            "the first build on the clock: {:?}",
            w.build
        );
        assert!(
            ran.iter()
                .any(|s| s.counts.publication > 0 && s.used > Duration::ZERO),
            "the first publication on the clock: {:?}",
            w.build
        );
    }
}

/// The loops of the check of a tree the worker builds: enough for the worker's results of a
/// debug build to come while the window is resized every loop.
const WORKER_CHECKED_LOOPS: usize = 400;

/// CX1-2: a window of the largest tree, which the worker builds, resized every loop takes the
/// worker's results all the same: its loops install and publish them, and once the resizes stop
/// it shows its last size.
#[test]
fn a_worker_tree_resized_every_loop_installs_and_publishes_its_results() {
    let report = measure(largest(Dress::Bare), 1, WORKER_CHECKED_LOOPS, &mut []);
    assert_eq!(
        report.invalid(koke_ui::Place::Worker),
        None,
        "{:?}",
        report.counts
    );
}

/// J-5816 (a): with eight windows of the largest loop tree, each a layout of 320 µs on the UI
/// clock, a loop lays out one, and every window's layout lands within a bounded number of loops
/// through the measurement's resizes, hovers and maximizes.
#[test]
fn eight_windows_of_the_loop_tree_each_land_within_a_bounded_number_of_loops() {
    let cpu = Rc::new(crate::app::ui::ui_clock::fake::TickingCpu::new(
        Duration::from_micros(320),
    ));
    let report = measure_on(largest_loop_tree(), MANY, 48, &mut [], cpu);
    assert!(
        report.landed_within <= 2 * MANY,
        "a window waited {} loops: {report:?}",
        report.landed_within
    );
}

/// The configurations hold the three parts of C16's share (J-5552): trees the worker builds,
/// whose results the loop installs and publishes, and a tree the loop lays out itself.
#[test]
fn the_measured_configurations_are_built_on_the_worker_and_in_the_loop() {
    let places: Vec<koke_ui::Place> = configurations()
        .iter()
        .map(|(_, tree)| koke_ui::presence(tree, DRAWN).place)
        .collect();
    assert!(places.contains(&koke_ui::Place::Worker), "{places:?}");
    assert!(
        places.contains(&koke_ui::Place::Frame),
        "a tree the loop lays out: {places:?}"
    );
}

/// The largest tree the loop lays out is as large as the loop takes (one leaf more is laid out
/// on the worker; the old loop tree, of the bound before J-5994, is too), and its measurement's
/// loops lay it out on the main loop's thread.
#[test]
fn the_largest_loop_tree_s_loops_lay_it_out_on_the_main_loop() {
    use crate::app::ui::revision::RevisionAudit;
    use crate::app::ui::revision::audit::{On, Work};
    use crate::app::ui::test_support::largest::{loop_leaves, loop_tree};

    let tree = largest_loop_tree();
    let place = |tree: &koke_ui::Tree| koke_ui::presence(tree, DRAWN).place;
    assert_eq!(place(&tree), koke_ui::Place::Frame);
    let leaves = loop_leaves(SYNC_LAYOUT_NODES, koke_ui::limits::SYNC_LAYOUT_COST);
    assert_eq!(place(&loop_tree(leaves + 1)), koke_ui::Place::Worker);
    assert_eq!(place(&old_loop_tree()), koke_ui::Place::Worker);
    let audit = RevisionAudit::begin();
    let report = measure(tree, 1, CHECKED_LOOPS, &mut []);
    assert!(!report.ui.is_empty(), "loops that did UI work: {report:?}");
    assert!(
        audit.did(Work::Layout, On::Loop, On::Loop) >= CHECKED_LOOPS / 2,
        "laid out on the loop"
    );
    assert_eq!(audit.loop_worked_worker_trees(), 0);
}

/// The UI part of 4.11's combined measurement within C16's share of the main loop: every
/// configuration's p99 and longest UI time a loop at most [`UI_SHARE`] over the loops that are
/// not the UI clock's exceptions, and no exception among its measured loops, its first build's
/// or a redeclaration's (m7-plan C16-6's gate; T3-1, T3-2, L1-1: J-5552's exception, the 256-node
/// loop layout under U5's line, is gone with the bound of 384; the forced rests reported, not
/// failed). Every loop's p99 and longest are reported too.
#[test]
#[ignore = "a measurement: run in a release build (m7-plan 4.11, C16-6)"]
fn the_loop_s_ui_work_stays_within_its_share_on_the_ui_clock() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let mut over = Vec::new();
    let configurations = configurations();
    let (name, tree) = &configurations[0];
    let report = measure(tree.clone(), 1, LOOPS, &mut []);
    print(&format!("warm-up: {name}"), 1, &report);
    let mut invalid = Vec::new();
    if let Some(why) = report.invalid(koke_ui::presence(tree, DRAWN).place) {
        invalid.push(format!("warm-up {name} x1: {why}"));
    }
    println!(
        "  (the warm-up: the first configuration's {LOOPS} loops in the process, after its first \
         build, whose loops are the process's first; both held to the share: J-5878's longest \
         loop was the estimated runs' handoff, no cold start; J-5920)"
    );
    if let Some(why) = report.over() {
        over.push(format!("warm-up {name} x1: {why}"));
    }
    // The process's first loops (the map and the first build) are held to the share as the
    // warm-up's are (J-5899), with no exception (T3-2).
    if let Some(why) = report.build_loops().over() {
        over.push(format!("warm-up {name} x1, its first build: {why}"));
    }
    // The run's exceptions, every population's together (J-6056).
    let mut run_exceptions = report.exceptions + report.build_loops().exceptions as u64;
    let mut exceptions = Vec::new();
    for (name, tree) in configurations {
        for windows in [1, MANY] {
            let report = measure(tree.clone(), windows, LOOPS, &mut []);
            print(&name, windows, &report);
            exceptions.push(report.exceptions_line(&name, windows));
            run_exceptions += report.exceptions + report.build_loops().exceptions as u64;
            if let Some(why) = report.invalid(koke_ui::presence(&tree, DRAWN).place) {
                invalid.push(format!("{name} x{windows}: {why}"));
            }
            if let Some(why) = report.over() {
                over.push(format!("{name} x{windows}: {why}"));
            }
            // Every configuration's first build, as the warm-up's (L1-1, T3-2).
            if let Some(why) = report.build_loops().over() {
                over.push(format!("{name} x{windows}, its first build: {why}"));
            }
        }
    }
    for (name, from, to) in redeclarations() {
        for windows in [1, MANY] {
            let loops = redeclare(from.clone(), to.clone(), windows);
            let built = BuildLoops::of(&loops);
            print_loops(
                &format!("redeclared, {name}, {windows} windows"),
                &loops,
                &built,
            );
            exceptions.push(format!(
                "redeclared {name} x{windows}: {} (longest unit {:?})",
                built.exceptions,
                built
                    .overran
                    .and_then(|(_, s)| s.overran)
                    .unwrap_or_default()
            ));
            run_exceptions += built.exceptions as u64;
            if let Some(why) = built.over() {
                over.push(format!("redeclared {name} x{windows}: {why}"));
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
    assert!(over.is_empty(), "the UI's share of the loop: {over:?}");
}

/// The exceptions' summary names a configuration's exceptions in its first build too (the loops
/// before the measured ones), with its longest unit: a unit of several ms there does not hide
/// behind a measured "0" (J-5987's purpose).
#[test]
fn the_exceptions_summary_names_the_first_build_s_exceptions() {
    let spent = |used: Duration, overran: Option<Duration>| Spent {
        used,
        units: 1,
        counts: UnitCounts::default(),
        overran,
        parts: crate::app::ui::ui_clock::Parts::default(),
        deferred: 0,
    };
    let report = Report {
        ui: Vec::new(),
        plain: Vec::new(),
        shares: Vec::new(),
        exceptions: 0,
        rests: 0,
        longest: None,
        overran: None,
        first: Vec::new(),
        deferred: 0,
        landed_within: 0,
        renewed_within: 0,
        counts: UnitCounts::default(),
        converged: None,
        build: vec![
            spent(Duration::from_micros(200), None),
            spent(
                Duration::from_micros(4300),
                Some(Duration::from_micros(4200)),
            ),
            spent(Duration::from_micros(700), Some(Duration::from_micros(600))),
        ],
    };
    let line = report.exceptions_line("a tree", 8);
    assert!(
        line.contains("a tree x8: 0 (longest unit 0ns)")
            && line.contains("first build: 2 (longest unit 4.2ms)"),
        "{line}"
    );
}

/// T3-1, T3-2: the line reads the exceptions too: a report whose loops are within the share but
/// more of whose units overran it than allowed is over, as is one with no loop to read; a first
/// build's loops are read the same way, an exception past J-5552's line over.
#[test]
fn the_line_fails_an_exception_and_an_empty_population() {
    let spent = |used: Duration, overran: Option<Duration>| Spent {
        used,
        units: 1,
        counts: UnitCounts::default(),
        overran,
        parts: crate::app::ui::ui_clock::Parts::default(),
        deferred: 0,
    };
    let report = |plain: Vec<Duration>, exceptions: u64| Report {
        ui: plain.clone(),
        plain,
        shares: Vec::new(),
        exceptions,
        rests: 0,
        longest: None,
        overran: None,
        first: Vec::new(),
        deferred: 0,
        landed_within: 0,
        renewed_within: 0,
        counts: UnitCounts::default(),
        converged: None,
        build: Vec::new(),
    };
    let within = vec![Duration::from_micros(300); 10];
    assert_eq!(report(within.clone(), 0).over(), None);
    assert!(
        report(within, 2).over().is_some(),
        "more exceptions than allowed"
    );
    assert!(report(Vec::new(), 0).over().is_some(), "no loop read");
    let quiet = [spent(Duration::from_micros(300), None)];
    assert_eq!(BuildLoops::of(&quiet).over(), None);
    let once = [
        spent(Duration::from_micros(300), None),
        spent(Duration::from_micros(600), Some(Duration::from_micros(520))),
    ];
    assert_eq!(
        BuildLoops::of(&once).over(),
        None,
        "one exception within its line"
    );
    let overran = [
        spent(Duration::from_micros(300), None),
        spent(Duration::from_micros(900), Some(Duration::from_micros(880))),
    ];
    assert!(
        BuildLoops::of(&overran).over().is_some(),
        "a first build's exception"
    );
}

/// L1-1: a redeclaration's loops, from the new tree's declaration until every window shows it,
/// are read on the measured clock, its installs and publication among them.
#[test]
fn a_redeclaration_s_loops_are_read_on_the_measured_clock() {
    let loops = redeclare(largest(Dress::Bare), largest(Dress::Bare), 1);
    let ran: Vec<&Spent> = loops.iter().filter(|s| s.units > 0).collect();
    assert!(
        ran.iter().any(|s| s.counts.install > 0) && ran.iter().any(|s| s.counts.publication > 0),
        "{loops:?}"
    );
}

/// J-6056: the run's exceptions are counted together: one in the whole run passes, two in two
/// configurations (each within its own count) do not.
#[test]
fn a_run_holds_its_exceptions_to_one_over_all_its_configurations() {
    assert_eq!(run_exceptions_over(0), None);
    assert_eq!(run_exceptions_over(EXCEPTIONS_ALLOWED), None);
    assert!(run_exceptions_over(EXCEPTIONS_ALLOWED + 1).is_some());
}
