// SPDX-License-Identifier: GPL-3.0-or-later
//! F's combined measurement of the main loop (m7-plan 4.11's last row, C16-6; J-5552): the
//! loop's UI work and each output's frame in one loop of the fixture's, paced at 144 Hz on the
//! real clock. The frame is [`FrameShare`], the 'frame' [`LoopShare`]: one share an output, its
//! `State::scene_at` for the output's next frame (the effects' evaluation, the simulations'
//! catch-up and the overview's frame run in it) on the main thread's CPU clock, with the forced
//! rests its catch-up counted.
//!
//! The scenario, on the fixture's two outputs ([`Fixture::two_outputs`]) with the default
//! package held on the product path (kokeWM's built-ins retired) and kokeWM's own decoration the
//! largest tree the loop lays out itself: eight windows map (their decorations built and
//! published; five on the first output, three on the second, every other one of the app id
//! [`SECOND`]), a group switch on the first output and back, every window held and swung (the
//! default package's Wobbly and a second simulation, [`two_simulations`]), all but one let go,
//! a stall of [`STALL`], the last let go, the expo opened and closed (Super+E), quiet loops.
//! After the map, one window a loop takes a new buffer (a client's redraw), one not held.
//!
//! Reading (J-6105: recorded, not a gate): each share's and the UI clock's p99, longest and
//! median, by phase too; each output's frame with the loop's UI work against the loop's line
//! of 868 µs, read output frame by output frame (B9's recommendation: J-6152 allots the shares a
//! frame per output; the simulations' clock is fx's, so the first output's frame of a loop
//! steps every window and the second's holds no catch-up); and the forced rests, which 4.11
//! allows only after a stall (counted by share, and those no share counted): a forced rest
//! in a loop other than the stall's first fails the release measurement
//! ([`f_combined_main_loop_release`]), as does a stall whose frames jumped the simulations'
//! clock instead of catching up (a run too loaded to read). In any build a short run checks that the scenario runs
//! and the shares are reported. The release run, alone:
//! `scripts/capped.sh --mem 4G --timeout 1800 -- <the lib test binary> --exact
//! app::ui::drive::tests::loop_budget::f_combined_main_loop_release --ignored --nocapture
//! --test-threads=1`.
//!
//! The forced-rest rule's L2 ([`forced_rests_come_only_after_a_real_stall`]) holds the same rule
//! on a fake CPU meter whose catch-up costs each window S3's worst per grid step.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId, HeadIdentity, PolicyOutputId, SimulationChoice as Rule,
    SimulationId, SimulationRule, WindowMatch,
};
use koke_time::{Clock as _, MonoTime};
use koke_timing::MAX_SIM_ADVANCE;

use super::ui_clock_budget::LoopShare;
use super::white;
use crate::app::State;
use crate::app::clock::MonotonicClock;
use crate::app::declared_copy::source::BuiltIns;
use crate::app::effects::simulations::default_wobbly;
use crate::app::policy::bridge::{Effect, policy_window};
use crate::app::policy::declarations::simulations::SimulationSet;
use crate::app::presentation::{FrameId, Redraw};
use crate::app::ui::test_support::largest::largest_loop_tree;
use crate::app::ui::ui_clock::{CpuTime as _, Spent, ThreadCpu};
use crate::fx::CpuMeter;
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, DecorationMode, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_E, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// A 144 Hz frame: the loops' pace and how far ahead of now a frame's target is.
const FRAME: Duration = Duration::from_nanos(6_944_444);
/// The stall: its loop's frames come this long after the previous loop's, about the longest
/// catch-up the simulation clock steps rather than jumps (4.11's stall: 58 grid steps). Past
/// [`MAX_SIM_ADVANCE`] (250 ms) the clock jumps instead: every moving mesh rests, the held one
/// too, and nothing catches up; the margin is the sleep's overshoot.
const STALL: Duration = Duration::from_millis(240);
const _: () = assert!(STALL.as_nanos() < MAX_SIM_ADVANCE.as_nanos());
/// The loop's line (ADR-031 decision 18): 4.11's combined measurement reads each output
/// frame with the loop's UI work against it.
const LOOP_LINE: Duration = Duration::from_micros(868);
/// The scenario's windows.
const WINDOWS: usize = 8;
/// Of them, those on the first output (the rest on the second).
const ON_FIRST: usize = 5;
/// The app id of the windows the second simulation's rule names.
const SECOND: &str = "org.example.second";
/// The most loops the expo takes to close (two seconds at the loops' pace).
const CLOSED_WITHIN: usize = 288;
/// The simulations' grid step (1/240 s, Rust's integration grid).
const GRID: Duration = Duration::from_nanos(4_166_667);

/// The 'frame' share of output `output` (4.11's combined measurement): its frame for a target
/// a frame ahead of now (`State::scene_at`, then its submission told), and the forced rests
/// that frame's catch-up counted.
pub(super) struct FrameShare {
    output: OutputId,
    name: &'static str,
}

impl FrameShare {
    /// One share for each of `fixture`'s outputs (at most two), named `frame 1`, `frame 2` in
    /// the outputs' order.
    pub(super) fn of_each(fixture: &Fixture) -> Vec<Self> {
        const NAMES: [&str; 2] = ["frame 1", "frame 2"];
        let outputs = fixture.output_ids();
        assert!(outputs.len() <= NAMES.len(), "a name for each output");
        outputs
            .into_iter()
            .zip(NAMES)
            .map(|(output, name)| Self { output, name })
            .collect()
    }
}

impl LoopShare for FrameShare {
    fn name(&self) -> &'static str {
        self.name
    }

    fn run(&mut self, state: &mut State) -> usize {
        let rests = state.fx().forced_rests();
        let target = MonotonicClock.now().checked_add(FRAME).expect("a time");
        drop(state.scene_at(self.output, target));
        state.take_redraw();
        let frame = FrameId(target.since_origin().as_nanos() as u64);
        state.output_redrawn(self.output, Redraw::Submitted(frame));
        usize::try_from(state.fx().forced_rests() - rests).unwrap_or(usize::MAX)
    }
}

/// The default package's Wobbly (simulation 1, every window while `effects.wobbly.enabled`)
/// and a second simulation (2: the Wobbly of another reach) for the windows of [`SECOND`],
/// whose rule comes first.
fn two_simulations() -> SimulationSet {
    let (wobbly, mut rules) = default_wobbly::declarations();
    let mut second = wobbly.clone();
    second.id = SimulationId(2);
    second.body.as_mut().expect("a body").reach = 400.0;
    rules.insert(
        0,
        SimulationRule {
            window_match: Some(WindowMatch {
                app_id: SECOND.into(),
                roles: Vec::new(),
            }),
            choice: Rule::Simulation(SimulationId(2)),
            enabled_by_config: None,
        },
    );
    SimulationSet::of([Arc::new(wobbly), Arc::new(second)], rules)
}

/// The state's simulations are [`two_simulations`].
fn hold_two_simulations(state: &mut State) {
    state
        .policy
        .declarations_mut()
        .declare_simulations(two_simulations());
    state.follow_declared_simulations();
}

/// Where window `k` of the scenario rests: the first [`ON_FIRST`] on the first output, the
/// rest on the second (right of it), 64x48.
fn rest_of(k: usize) -> Rect<f64, GlobalLogical> {
    let (x, row) = if k < ON_FIRST {
        (100.0 + 200.0 * k as f64, 0)
    } else {
        (1380.0 + 200.0 * (k - ON_FIRST) as f64, 1)
    };
    let at = Point::new(x, 150.0 + 100.0 * f64::from(row));
    Rect::new(at, Size::new(64.0, 48.0).expect("a size")).expect("a rect")
}

/// The phases of the scenario, as its report names them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Phase {
    Map,
    Switch,
    Wobble,
    Stall,
    Expo,
    Quiet,
}

impl Phase {
    const ALL: [Self; 6] = [
        Self::Map,
        Self::Switch,
        Self::Wobble,
        Self::Stall,
        Self::Expo,
        Self::Quiet,
    ];
}

/// What one loop took.
#[derive(Debug)]
struct Loop {
    phase: Phase,
    /// The first loop after the stall.
    stalled: bool,
    /// The UI clock's reading of each of the fixture's loops since the last (the loop itself,
    /// and those a client's roundtrip before it ran).
    ui: Vec<Spent>,
    /// Each share's main-thread CPU, in the shares' order.
    shares: Vec<Duration>,
    /// Each share's forced rests.
    rests: Vec<usize>,
    /// The forced rests since the previous loop that no share counted (the windows' events).
    elsewhere: usize,
    /// How long after the previous loop's frames this loop's began (zero for the first).
    gap: Duration,
}

impl Loop {
    /// The UI clock's time of the loop's UI work.
    fn ui_used(&self) -> Duration {
        self.ui.iter().map(|s| s.used).sum()
    }
}

/// How long each phase of the scenario runs, in loops.
#[derive(Copy, Clone, Debug)]
struct Plan {
    /// Each way of the group switch.
    switch: usize,
    /// The windows held and swung.
    wobble: usize,
    /// After all but one were let go, before the stall.
    released: usize,
    /// The stall ([`STALL`]; the check in any build runs beside the whole gate, its margin
    /// for the sleep's overshoot wider).
    stall: Duration,
    /// After the stall.
    stalled: usize,
    /// The expo open, and again after it was asked to close (at most, until it closed).
    expo: usize,
    quiet: usize,
}

impl Plan {
    /// The check that runs in any build.
    const SHORT: Self = Self {
        switch: 6,
        wobble: 8,
        released: 2,
        stall: Duration::from_millis(200),
        stalled: 6,
        expo: 6,
        quiet: 4,
    };
    /// The release measurement's.
    const MEASURED: Self = Self {
        switch: 60,
        wobble: 150,
        released: 2,
        stall: STALL,
        stalled: 150,
        expo: 80,
        quiet: 200,
    };
}

/// What the scenario saw happen, for the check that it ran.
#[derive(Debug, Default)]
struct Seen {
    /// The windows mapped, all showing their tree.
    built: usize,
    /// The group switch started the default package's slide.
    slid: bool,
    /// Windows that wobbled once held, and of them those on the second simulation.
    wobbled: usize,
    on_second: usize,
    /// The expo opened, then closed.
    expo_opened: bool,
    expo_closed: bool,
}

/// The scenario's fixture, its client and windows, and its shares.
struct Combined {
    fixture: Fixture,
    client: TestClient,
    toplevels: Vec<ClientToplevel>,
    ids: Vec<WindowId>,
    shares: Vec<Box<dyn LoopShare>>,
    loops: Vec<Loop>,
    nodes: usize,
    first: OutputId,
    seen: Seen,
    /// When the last loop's frames began.
    frames_at: Option<MonoTime>,
    /// The forced rests fx had counted when the last loop ended.
    rested: u64,
}

impl Combined {
    /// The fixture of two outputs with the default package held on the product path, the two
    /// simulations, kokeWM's decoration the largest loop tree on the real UI clock; no window.
    fn new() -> Self {
        let tree = largest_loop_tree();
        let nodes = tree.len();
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        fixture.bypass_trial_markers();
        let state = fixture.state_mut();
        state.animate_as_configured();
        state.set_built_ins(BuiltIns::Retired);
        state.hold_the_default_package();
        hold_two_simulations(state);
        state.set_decoration_cpu(Rc::new(ThreadCpu));
        state.record_decoration_loops();
        state.set_own_decoration(Some(Arc::new(tree)));
        let client = fixture.connect().expect("a client");
        let shares = FrameShare::of_each(&fixture)
            .into_iter()
            .map(|share| Box::new(share) as Box<dyn LoopShare>)
            .collect();
        let first = fixture.output_ids()[0];
        Self {
            fixture,
            client,
            toplevels: Vec::new(),
            ids: Vec::new(),
            shares,
            loops: Vec::new(),
            nodes,
            first,
            seen: Seen::default(),
            frames_at: None,
            rested: 0,
        }
    }

    /// The scenario of `plan` (the module's), loop by loop.
    fn run(plan: Plan) -> Self {
        let mut c = Self::new();
        for k in 0..WINDOWS {
            c.map(k);
        }
        c.until_built();
        c.groups();
        for group in [2, 1] {
            c.switch(group);
            c.ticks(Phase::Switch, plan.switch);
        }
        let held = c.hold();
        for k in 0..plan.wobble {
            c.swing(&held, k);
            c.tick(Phase::Wobble, None);
        }
        let (last, others) = held.split_last().expect("held windows");
        for &(id, _) in others {
            c.release(id);
        }
        c.ticks(Phase::Wobble, plan.released);
        c.tick(Phase::Stall, Some(plan.stall));
        c.ticks(Phase::Stall, plan.stalled.saturating_sub(1));
        c.release(last.0);
        c.expo(plan.expo);
        c.ticks(Phase::Quiet, plan.quiet);
        c
    }

    fn state(&mut self) -> &mut State {
        self.fixture.state_mut()
    }

    /// One loop of the fixture's, then each share, paced to [`FRAME`]; after a `stall`, the
    /// shares wait until that long after the previous loop's.
    fn tick(&mut self, phase: Phase, stall: Option<Duration>) {
        let began = MonotonicClock.now();
        self.redraw_one();
        let mut rounds = 0;
        self.fixture
            .pump_until(&mut [&mut self.client], |_, _| {
                rounds += 1;
                rounds > 1
            })
            .expect("a loop");
        let ui = self.state().take_decoration_loops();
        let mut shares = Vec::with_capacity(self.shares.len());
        let mut rests = Vec::with_capacity(self.shares.len());
        if let Some(stall) = stall {
            let until = self.frames_at.and_then(|last| last.checked_add(stall));
            let left = until.and_then(|until| until.checked_duration_since(MonotonicClock.now()));
            std::thread::sleep(left.unwrap_or_default());
        }
        let frames_at = MonotonicClock.now();
        let gap = (self.frames_at.replace(frames_at))
            .and_then(|last| frames_at.checked_duration_since(last))
            .unwrap_or_default();
        for share in &mut self.shares {
            let start = ThreadCpu.taken();
            rests.push(share.run(self.fixture.state_mut()));
            shares.push(ThreadCpu.taken() - start);
        }
        self.state().exchange_decoration_texts();
        let all = self.fixture.state().fx().forced_rests();
        let counted = rests.iter().sum::<usize>() as u64;
        let elsewhere = (all - std::mem::replace(&mut self.rested, all)).saturating_sub(counted);
        self.loops.push(Loop {
            phase,
            stalled: stall.is_some(),
            ui,
            shares,
            rests,
            elsewhere: usize::try_from(elsewhere).unwrap_or(usize::MAX),
            gap,
        });
        let took = MonotonicClock.now().checked_duration_since(began);
        std::thread::sleep(FRAME.saturating_sub(took.unwrap_or_default()));
    }

    fn ticks(&mut self, phase: Phase, n: usize) {
        for _ in 0..n {
            self.tick(phase, None);
        }
    }

    /// Window `k` maps (SSD, of [`SECOND`] if `k` is odd) over two loops.
    fn map(&mut self, k: usize) {
        let toplevel = self
            .client
            .create_toplevel_without_commit()
            .expect("a toplevel");
        let client = &mut self.client;
        client
            .decorate(toplevel, Some(DecorationMode::Server))
            .expect("a decoration");
        client.set_title(toplevel, "t").expect("a title");
        if k % 2 == 1 {
            client.set_app_id(toplevel, SECOND).expect("an app id");
        }
        client.commit(toplevel).expect("the initial commit");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        self.client
            .ack_configure_and_attach_shm(toplevel, white(64, 48))
            .expect("mapped");
        self.toplevels.push(toplevel);
        for _ in 0..50 {
            self.tick(Phase::Map, None);
            let new = (self.fixture.state().windows().iter())
                .map(|(id, _)| id)
                .find(|id| !self.ids.contains(id));
            if let Some(id) = new {
                self.ids.push(id);
                self.tick(Phase::Map, None);
                return;
            }
        }
        panic!("window {k} never mapped");
    }

    /// Loops until every window shows its tree.
    fn until_built(&mut self) {
        for _ in 0..2000 {
            let state = self.fixture.state();
            let built = (self.ids.iter())
                .filter(|id| {
                    state
                        .decoration_revision(**id)
                        .is_some_and(|r| r.tree().len() == self.nodes)
                })
                .count();
            if built == self.ids.len() {
                self.seen.built = built;
                return;
            }
            self.tick(Phase::Map, None);
        }
        panic!("the windows never showed their tree");
    }

    /// One window not held takes a new buffer (its width one of three), round-robin.
    fn redraw_one(&mut self) {
        if self.ids.len() < WINDOWS {
            return;
        }
        let round = self.loops.len();
        let k = round % WINDOWS;
        if self.fixture.state().fx().wobbles(self.ids[k]) {
            return;
        }
        let toplevel = self.toplevels[k];
        let buffer = white(64 + (round % 3) as i32, 48);
        if self.client.is_configured(toplevel) {
            self.client.ack_configure_and_attach_shm(toplevel, buffer)
        } else {
            self.client.attach_shm(toplevel, buffer).map(drop)
        }
        .expect("a new buffer");
    }

    /// The windows placed ([`rest_of`]); groups 1 and 2 on the first output's grid row (its
    /// windows in 1, shown) and group 3 on the second (its windows, shown).
    fn groups(&mut self) {
        let head = |connector: &str| {
            Some(HeadIdentity {
                make: String::new(),
                model: String::new(),
                serial: String::new(),
                connector: connector.into(),
            })
        };
        let mut commands = vec![Command::DeclareGroups(vec![
            GroupDecl {
                id: GroupId(1),
                name: "1".into(),
                output: head("fixture-1"),
                cell: Some(GridCell { column: 0, row: 0 }),
            },
            GroupDecl {
                id: GroupId(2),
                name: "2".into(),
                output: head("fixture-1"),
                cell: Some(GridCell { column: 1, row: 0 }),
            },
            GroupDecl {
                id: GroupId(3),
                name: "3".into(),
                output: head("fixture-2"),
                cell: None,
            },
        ])];
        for (k, &id) in self.ids.clone().iter().enumerate() {
            self.state()
                .apply_effect(Effect::Wm(WmOp::Place(id, rest_of(k))));
            commands.push(Command::SetGroup {
                id: policy_window(id),
                group: Some(GroupId(if k < ON_FIRST { 1 } else { 3 })),
            });
        }
        let outputs = self.fixture.output_ids();
        for (output, group) in [(outputs[0], 1), (outputs[1], 3)] {
            commands.push(Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: GroupId(group),
                transition: None,
            });
        }
        self.state().apply_commands(commands, 4);
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// The first output switches to `group`, the default package's slide as the policy says
    /// none.
    fn switch(&mut self, group: u32) {
        let output = PolicyOutputId(self.first.0);
        self.state().apply_commands(
            vec![Command::ActivateGroup {
                output,
                group: GroupId(group),
                transition: None,
            }],
            4,
        );
        let started = self.fixture.state().fx().started(self.ids[0]);
        self.seen.slid |= matches!(started, crate::fx::Started::Declared { .. });
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// Every window held by the pointer with its rule's simulation, where it rests; the held
    /// windows and their rests.
    fn hold(&mut self) -> Vec<(WindowId, Rect<f64, GlobalLogical>)> {
        let now = MonotonicClock.now();
        let mut held = Vec::new();
        for &id in &self.ids.clone() {
            let state = self.fixture.state_mut();
            let choice = state.simulation_choice(id);
            let rest = state.windows().rect(id).expect("placed");
            let at = Point::new(rest.left() + 10.0, rest.top() + 10.0);
            state
                .fx_mut()
                .grab(id, &choice, rest, Scale120::ONE, at, now);
            if state.fx().wobbles(id) {
                self.seen.wobbled += 1;
                if let crate::fx::SimulationChoice::Declared(sim) = &choice {
                    self.seen.on_second += usize::from(sim.id == 2);
                }
            }
            held.push((id, rest));
        }
        held
    }

    /// The held windows swung to their places of loop `k` (60 px to and fro a second).
    fn swing(&mut self, held: &[(WindowId, Rect<f64, GlobalLogical>)], k: usize) {
        let now = MonotonicClock.now();
        let dx = 60.0 * (k as f64 * std::f64::consts::TAU / 144.0).sin();
        for &(id, rest) in held {
            let to = Rect::new(Point::new(rest.left() + dx, rest.top()), rest.size()).unwrap();
            self.state().fx_mut().drag_to(id, to, Scale120::ONE, now);
        }
    }

    fn release(&mut self, id: WindowId) {
        let now = MonotonicClock.now();
        self.state().fx_mut().release(id, now);
    }

    /// Super+E opens the expo on the first output; after `loops`, Super+E closes it, and the
    /// loops run until it closed (at most [`CLOSED_WITHIN`]).
    fn expo(&mut self, loops: usize) {
        self.fixture.pointer_at(640.0, 400.0);
        self.super_e();
        self.seen.expo_opened = self.fixture.state().overview_shown().is_some();
        self.ticks(Phase::Expo, loops);
        self.super_e();
        for _ in 0..CLOSED_WITHIN {
            self.tick(Phase::Expo, None);
            if self.fixture.state().overview_shown().is_none() {
                break;
            }
        }
        self.seen.expo_closed = self.fixture.state().overview_shown().is_none();
    }

    fn super_e(&mut self) {
        for (key, pressed) in [
            (KEY_LEFTMETA, true),
            (KEY_E, true),
            (KEY_E, false),
            (KEY_LEFTMETA, false),
        ] {
            self.fixture.key(key, pressed);
        }
    }

    fn share_names(&self) -> Vec<&'static str> {
        self.shares.iter().map(|s| s.name()).collect()
    }
}

/// The median, p99 and longest of `values`.
fn quantiles(mut values: Vec<Duration>) -> (Duration, Duration, Duration) {
    if values.is_empty() {
        return Default::default();
    }
    values.sort_unstable();
    (
        values[values.len() / 2],
        values[values.len() * 99 / 100],
        values[values.len() - 1],
    )
}

fn line(values: Vec<Duration>) -> String {
    let n = values.len();
    let (median, p99, longest) = quantiles(values);
    format!("p99 {p99:?}, longest {longest:?}, median {median:?} ({n} loops)")
}

/// The forced rests of loops other than the stall's first: (loop, phase, rests by share, and
/// those no share counted).
fn rests_out_of_the_stall(loops: &[Loop]) -> Vec<(usize, Phase, Vec<usize>, usize)> {
    (loops.iter().enumerate())
        .filter(|(_, l)| !l.stalled && (l.elsewhere > 0 || l.rests.iter().any(|&r| r > 0)))
        .map(|(k, l)| (k, l.phase, l.rests.clone(), l.elsewhere))
        .collect()
}

/// Prints what the scenario's loops took (the module's reading).
fn print(c: &Combined) {
    let names = c.share_names();
    let loops = &c.loops;
    let ui: Vec<Spent> = loops.iter().flat_map(|l| l.ui.iter().copied()).collect();
    let worked: Vec<Duration> = (ui.iter())
        .filter(|s| s.units > 0)
        .map(|s| s.used)
        .collect();
    let exceptions = ui.iter().filter(|s| s.overran.is_some()).count();
    let publications: usize = ui.iter().map(|s| s.counts.publication).sum();
    println!(
        "F combined main loop: {} loops ({} fixture loops with UI work, {publications} \
         publications, {exceptions} UI clock exceptions); {:?}",
        loops.len(),
        worked.len(),
        c.seen
    );
    println!("  UI clock: {}", line(worked));
    for (s, name) in names.iter().enumerate() {
        let all = loops.iter().map(|l| l.shares[s]).collect();
        println!("  {name}: {}", line(all));
        for phase in Phase::ALL {
            let of: Vec<Duration> = (loops.iter())
                .filter(|l| l.phase == phase)
                .map(|l| l.shares[s])
                .collect();
            println!("    {phase:?}: {}", line(of));
        }
        let with_ui: Vec<Duration> = loops.iter().map(|l| l.ui_used() + l.shares[s]).collect();
        let over = with_ui.iter().filter(|&&d| d > LOOP_LINE).count();
        println!(
            "  {name} with the loop's UI work (B9: an output frame against {LOOP_LINE:?}): {}; \
             {over} over",
            line(with_ui)
        );
    }
    let total: Vec<usize> = (0..names.len())
        .map(|s| loops.iter().map(|l| l.rests[s]).sum())
        .collect();
    let stalled: usize = (loops.iter())
        .filter(|l| l.stalled)
        .flat_map(|l| l.rests.iter())
        .sum();
    let elsewhere: usize = loops.iter().map(|l| l.elsewhere).sum();
    let gap = loops.iter().find(|l| l.stalled).map(|l| l.gap);
    println!(
        "  forced rests: {total:?} by share, {elsewhere} no share counted; {stalled} in the \
         stall's first loop (its frames {gap:?} after the previous loop's); out of it (loop, \
         phase, by share, elsewhere): {:?}",
        rests_out_of_the_stall(loops)
    );
}

/// In any build: the scenario runs through its phases on both outputs (the stall among them),
/// and each output's frame share is reported for every loop.
#[test]
fn the_combined_main_loop_runs_its_scenario_and_reports_each_share() {
    let mut c = Combined::run(Plan::SHORT);
    print(&c);
    assert_eq!(c.share_names(), ["frame 1", "frame 2"]);
    assert!(
        c.loops
            .iter()
            .all(|l| l.shares.len() == 2 && l.rests.len() == 2)
    );
    for phase in Phase::ALL {
        assert!(c.loops.iter().any(|l| l.phase == phase), "{phase:?} ran");
    }
    assert_eq!(c.loops.iter().filter(|l| l.stalled).count(), 1);
    // The stall ran; whether its frames caught up within `MAX_SIM_ADVANCE` is the release
    // measurement's to judge: on the gate's loaded real clock a sleep overshoots the 50 ms
    // between the two (AU-T-7). The gap is printed above.
    let stall = c.loops.iter().find(|l| l.stalled).expect("the stall").gap;
    assert!(stall >= Plan::SHORT.stall, "the stall ran: {stall:?}");
    let outputs = c.fixture.output_ids();
    let now = MonotonicClock.now();
    let drawn: Vec<usize> = (outputs.into_iter())
        .map(|output| c.state().scene_at(output, now).windows.len())
        .collect();
    assert_eq!(
        drawn,
        [ON_FIRST, WINDOWS - ON_FIRST],
        "each output draws its windows"
    );
    let seen = &c.seen;
    assert_eq!(seen.built, WINDOWS, "every window showed its tree");
    assert!(seen.slid, "the default package's slide");
    assert_eq!(seen.wobbled, WINDOWS, "every held window wobbled");
    assert_eq!(seen.on_second, WINDOWS / 2, "half on the second simulation");
    assert!(seen.expo_opened && seen.expo_closed, "{seen:?}");
    let publications: usize = (c.loops.iter())
        .flat_map(|l| &l.ui)
        .map(|s| s.counts.publication)
        .sum();
    assert!(publications > 0, "the loops published");
}

/// The stall's frames came within [`MAX_SIM_ADVANCE`] of the previous loop's: the windows
/// caught up rather than jumped the simulation clock.
fn assert_caught_up(c: &Combined, plan: Plan) {
    let stall = c.loops.iter().find(|l| l.stalled).expect("the stall").gap;
    assert!(
        stall >= plan.stall && stall <= MAX_SIM_ADVANCE,
        "the stall's frames catch up rather than jump the simulation clock: {stall:?}"
    );
}

/// F's release measurement of the combined main loop (m7-plan 4.11; the module's reading):
/// printed for the record (J-6105); fails only on a forced rest out of the stall's first loop
/// (4.11's rule) or a scenario that did not run.
#[test]
#[ignore = "F's release measurement: run alone in release under scripts/capped.sh --mem 4G"]
fn f_combined_main_loop_release() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let c = Combined::run(Plan::MEASURED);
    print(&c);
    let seen = &c.seen;
    assert!(
        seen.built == WINDOWS
            && seen.slid
            && seen.wobbled == WINDOWS
            && seen.on_second == WINDOWS / 2
            && seen.expo_opened
            && seen.expo_closed,
        "{seen:?}"
    );
    assert_caught_up(&c, Plan::MEASURED);
    let out = rests_out_of_the_stall(&c.loops);
    assert!(out.is_empty(), "forced rests out of the stall: {out:?}");
}

/// A CPU meter on which a declared window's catch-up costs [`PER_STEP`] for each grid step of
/// the frame's: each reading is that past the one before, as the test sets it for the frame's
/// gap ([`StepMeter::frame`]).
#[derive(Debug, Default)]
struct StepMeter {
    now: Cell<Duration>,
    charge: Cell<Duration>,
}

/// S3's worst per grid step of the default Wobbly's 4x4 mesh (73–97 µs for 61 steps).
const PER_STEP: Duration = Duration::from_nanos(1_600);

impl StepMeter {
    /// The next measurements are of a frame `gap` after the one before.
    fn frame(&self, gap: Duration) {
        let steps = gap.as_nanos().div_ceil(GRID.as_nanos());
        self.charge
            .set(PER_STEP * u32::try_from(steps).unwrap_or(u32::MAX));
    }
}

impl CpuMeter for StepMeter {
    fn taken(&self) -> Duration {
        let now = self.now.get() + self.charge.get();
        self.now.set(now);
        now
    }
}

/// The forced-rest rule's L2 (m7-plan 4.11; J-5552): eight windows on two outputs, half on the
/// default Wobbly and half on a second simulation, each window's catch-up costing S3's worst
/// per grid step (the fake meter), dragged, then one held and the rest let go: frames
/// of both outputs at 60 Hz and at 144 Hz, and one 30 ms late, rest none; after a stall of
/// [`STALL`] the frame's catch-up is over the simulations' share and the back windows rest (the
/// held one does not); the quiet frames after it rest none again. The cap cuts at the share,
/// not at a stall's length: on this meter eight let-go windows reach it from a frame about
/// 45 ms late (recorded, not chased: J-6105).
#[test]
fn forced_rests_come_only_after_a_real_stall() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    for k in 0..WINDOWS {
        fixture
            .map_toplevel_with(
                &mut client,
                crate::testkit::client::ShmContents::Zero,
                |c, t| {
                    if k % 2 == 1 {
                        c.set_app_id(t, SECOND)?;
                    }
                    Ok(())
                },
            )
            .expect("a toplevel");
    }
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    for (k, &id) in ids.iter().enumerate() {
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rest_of(k))));
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let outputs = fixture.output_ids();
    let meter = Rc::new(StepMeter::default());
    let state = fixture.state_mut();
    state.animate_as_configured();
    hold_two_simulations(state);
    state.fx_mut().set_cpu_meter(meter.clone());
    let start = MonotonicClock.now();
    let mut last = start;
    let mut frame = |state: &mut State, at: MonoTime| {
        for &output in &outputs {
            meter.frame(at.checked_duration_since(last).unwrap_or_default());
            last = last.max(at);
            drop(state.scene_at(output, at));
        }
    };
    let mut seconds = Vec::new();
    let mut held = Vec::new();
    for (k, &id) in ids.iter().enumerate() {
        let choice = state.simulation_choice(id);
        if let crate::fx::SimulationChoice::Declared(sim) = &choice {
            seconds.push(sim.id);
        }
        let rest = rest_of(k);
        let at = Point::new(rest.left() + 10.0, rest.top() + 10.0);
        state
            .fx_mut()
            .grab(id, &choice, rest, Scale120::ONE, at, start);
        held.push((id, rest));
    }
    assert_eq!(
        (seconds.iter().filter(|&&s| s == 2).count(), seconds.len()),
        (WINDOWS / 2, WINDOWS),
        "half on each simulation"
    );
    let at = |ns: u64| start.checked_add(Duration::from_nanos(ns)).expect("a time");
    // Quiet: 60 Hz while every window is dragged, then all but the last let go; 144 Hz; then
    // a frame 30 ms late.
    let mut t = 0;
    for n in 1..=12 {
        t = n * 16_666_667;
        let dx = 60.0 * (n as f64 * std::f64::consts::TAU / 24.0).sin();
        for &(id, rest) in &held {
            let to = Rect::new(Point::new(rest.left() + dx, rest.top()), rest.size()).unwrap();
            state
                .fx_mut()
                .drag_to(id, to, Scale120::ONE, at(t - 1_000_000));
        }
        frame(state, at(t));
    }
    for &(id, _) in &held[..WINDOWS - 1] {
        state.fx_mut().release(id, at(t + 1_000_000));
    }
    for _ in 0..20 {
        t += 6_944_444;
        frame(state, at(t));
    }
    t += 30_000_000;
    frame(state, at(t));
    assert!(
        ids.iter().all(|&id| state.fx().wobbles(id)),
        "they all wobble still"
    );
    assert_eq!(state.fx().forced_rests(), 0, "no rest in a quiet loop");
    // A real stall.
    t += STALL.as_nanos() as u64;
    frame(state, at(t));
    let rested = state.fx().forced_rests();
    assert!(
        (1..=WINDOWS as u64 - 2).contains(&rested),
        "the cap: the held window's catch-up and the front let-go one's run, the back windows \
         rest (a jump of the clock would rest them all): {rested}"
    );
    assert!(
        state.fx().wobbles(ids[WINDOWS - 1]),
        "the held window steps on"
    );
    // Quiet again: no more rests.
    for _ in 0..30 {
        t += 6_944_444;
        frame(state, at(t));
    }
    assert_eq!(
        state.fx().forced_rests(),
        rested,
        "no rest after the catch-up"
    );
}
