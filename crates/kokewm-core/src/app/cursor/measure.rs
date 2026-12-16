// SPDX-License-Identifier: GPL-3.0-or-later
//! M8 F's release measurement of a live cursor's share of the output frames (m8-plan 3.2 and
//! 7's measurements; J-8410, J-8468): recorded, not a gate (J-6105). Each output's frame of
//! the policy's cursor, `State::scene_cursor_decoration_at` (the live cursors settled, the tree
//! played at the frame's target, its scene laid and compared with the pictures kept, a raster
//! asked of the worker or one taken from it), on the main thread's CPU clock, against the
//! allotment of 100 µs an output frame. The cursor is the sample's live ring
//! (`policy/samples/ui-cursor`, as the wire fixture `testdata/tier5/cursor-live` holds it)
//! declared through the product path at stage 5 and rasterized on a worker's thread as in a
//! session, on the fixture's two outputs side by side (1280x800 logical at 1.5, and at 1), paced
//! at 144 Hz on the real clock.
//!
//! The phases: still; moving in circles on the first output (the ring turns with the heading);
//! moving so with the left button held 200 ms of each 300 ms (the squash and the press's fade);
//! moving to and fro across the outputs' edge (both draw it, at their scales); and still again
//! until neither output asks for a frame for a while (it settled), then quiet frames.
//!
//! Printed: each phase's frames of each output (p99, longest, median; those that drew it), the
//! frames over the allotment, the worker's rasters (`kokectl debug ui`'s four counts), and the
//! frames it took to settle. A short run in any build checks that the scenario runs: the press
//! changes the picture, both outputs draw it on the edge, the worker rasterized, and it settles
//! with no output asking for a frame and no raster more. The release run, alone:
//! `scripts/capped.sh --mem 4G --timeout 1800 -- <the lib test binary> --exact
//! app::cursor::measure::a_live_cursors_share_of_the_frames_release --ignored --nocapture
//! --test-threads=1`.

use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::Duration;

use koke_policy::contract::{Command, FromPolicy};
use koke_policy::wire::Decoder;
use koke_time::Clock as _;

use crate::app::clock::MonotonicClock;
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};
use crate::input::OutputId;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;

/// A 144 Hz frame: the loops' pace and how far ahead of now a frame's target is.
const FRAME: Duration = Duration::from_nanos(6_944_444);
/// The main loop's allotment of a live cursor an output frame (J-8410).
const ALLOTMENT: Duration = Duration::from_micros(100);
/// The sample's ring as the SDK declares it at stage 5.
const SAMPLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier5/cursor-live.frames"
);
/// Where the circles are drawn on the first output (logical), and their radius.
const CENTRE: (f64, f64) = (640.0, 400.0);
const RADIUS: f64 = 150.0;
/// The outputs' edge, and how far either side of it the pointer goes.
const EDGE: f64 = 1280.0;
const ACROSS: f64 = 200.0;
/// A press's cycle: held this many frames of it (200 ms), then let go (100 ms).
const PRESS_CYCLE: usize = 43;
const HELD: usize = 29;
/// Settled: this many frames in a row in which no output asked for a frame.
const SETTLED: usize = 10;
/// The most frames it may take to settle (two seconds).
const SETTLE_WITHIN: usize = 288;

/// The scenario's phases, as its report names them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Phase {
    Still,
    Moving,
    Pressing,
    Crossing,
    Settling,
    Quiet,
}

impl Phase {
    const ALL: [Self; 6] = [
        Self::Still,
        Self::Moving,
        Self::Pressing,
        Self::Crossing,
        Self::Settling,
        Self::Quiet,
    ];
}

/// How long each phase runs, in frames (settling: until it settled).
#[derive(Copy, Clone, Debug)]
struct Plan {
    still: usize,
    moving: usize,
    /// Press cycles ([`PRESS_CYCLE`]).
    presses: usize,
    crossing: usize,
    quiet: usize,
}

impl Plan {
    /// The check that runs in any build.
    const SHORT: Self = Self {
        still: 4,
        moving: 24,
        presses: 2,
        crossing: 144,
        quiet: 4,
    };
    /// The release measurement's.
    const MEASURED: Self = Self {
        still: 144,
        moving: 288,
        presses: 10,
        crossing: 288,
        quiet: 144,
    };
}

/// One frame of the outputs.
#[derive(Debug)]
struct Frame {
    phase: Phase,
    /// Each output's share, in the outputs' order.
    shares: Vec<Duration>,
    /// Whether each output drew the cursor.
    drawn: Vec<bool>,
    /// Whether each output asks for its next frame for the cursor.
    animating: Vec<bool>,
    /// The first output's picture, if it drew one.
    picture: Option<Rc<[u8]>>,
}

/// The scenario's fixture and what its frames took.
struct Live {
    fixture: Fixture,
    outputs: Vec<OutputId>,
    frames: Vec<Frame>,
    /// The frames the cursor took to settle (`None`: it did not, within [`SETTLE_WITHIN`]).
    settled_in: Option<usize>,
    /// The worker's rasters when it settled, and at the end.
    rasters_settled: u64,
}

/// The sample's ring: the fixture's first batch's cursor declaration.
fn sample() -> Command {
    let mut decoder = Decoder::default();
    decoder.push(&std::fs::read(SAMPLE).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    (commands.into_iter())
        .find(|c| matches!(c, Command::DeclareCursor(_)))
        .expect("the ring's declaration")
}

impl Live {
    /// The fixture's two outputs with the theme's default shape, the pointer at [`CENTRE`],
    /// and the sample's ring declared at stage 5, rasterized on a worker.
    fn new() -> Self {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let state = fixture.state_mut();
        state.use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
        state.cursor.declared.rasterize_on_a_worker();
        state.apply_commands(vec![sample()], 5);
        assert!(
            fixture.state().cursor.declared.has_live(),
            "the sample's ring is declared live"
        );
        fixture.pointer_at(CENTRE.0, CENTRE.1);
        let outputs = fixture.output_ids();
        Self {
            fixture,
            outputs,
            frames: Vec::new(),
            settled_in: None,
            rasters_settled: 0,
        }
    }

    /// The scenario of `plan` (the module's), frame by frame.
    fn run(plan: Plan) -> Self {
        let mut c = Self::new();
        for _ in 0..plan.still {
            c.tick(Phase::Still);
        }
        let mut turn = 0;
        for _ in 0..plan.moving {
            c.circle(&mut turn);
            c.tick(Phase::Moving);
        }
        for _ in 0..plan.presses {
            for k in 0..PRESS_CYCLE {
                if k == 0 || k == HELD {
                    c.fixture.button(BTN_LEFT, k == 0);
                }
                c.circle(&mut turn);
                c.tick(Phase::Pressing);
            }
        }
        for k in 0..plan.crossing {
            let x = EDGE + ACROSS * (k as f64 * TAU / 144.0).sin();
            c.fixture.pointer_at(x, CENTRE.1);
            c.tick(Phase::Crossing);
        }
        c.fixture.pointer_at(CENTRE.0, CENTRE.1);
        let mut quiet = 0;
        for k in 0..SETTLE_WITHIN {
            c.tick(Phase::Settling);
            let last = c.frames.last().expect("a frame");
            quiet = if last.animating.iter().any(|&a| a) {
                0
            } else {
                quiet + 1
            };
            if quiet == SETTLED {
                c.settled_in = Some(k + 1);
                break;
            }
        }
        c.rasters_settled = c.fixture.state().cursor_raster_counts().rasters;
        for _ in 0..plan.quiet {
            c.tick(Phase::Quiet);
        }
        c
    }

    /// The pointer a step on along the circle (a turn each second).
    fn circle(&mut self, turn: &mut usize) {
        *turn += 1;
        let a = *turn as f64 * TAU / 144.0;
        let (x, y) = (CENTRE.0 + RADIUS * a.cos(), CENTRE.1 + RADIUS * a.sin());
        self.fixture.pointer_at(x, y);
    }

    /// Each output's frame of the cursor for a target a frame ahead of now, paced to
    /// [`FRAME`].
    fn tick(&mut self, phase: Phase) {
        let began = MonotonicClock.now();
        let target = began.checked_add(FRAME).expect("a time");
        let mut frame = Frame {
            phase,
            shares: Vec::with_capacity(self.outputs.len()),
            drawn: Vec::with_capacity(self.outputs.len()),
            animating: Vec::with_capacity(self.outputs.len()),
            picture: None,
        };
        for (n, &output) in self.outputs.iter().enumerate() {
            let state = self.fixture.state_mut();
            let start = ThreadCpu.taken();
            let drawn = state.scene_cursor_decoration_at(output, target);
            frame.shares.push(ThreadCpu.taken() - start);
            frame.animating.push(state.cursor_animating(output));
            if n == 0 {
                frame.picture = drawn.as_ref().map(|d| d.picture.pixels.clone());
            }
            frame.drawn.push(drawn.is_some());
        }
        self.frames.push(frame);
        let took = MonotonicClock.now().checked_duration_since(began);
        std::thread::sleep(FRAME.saturating_sub(took.unwrap_or_default()));
    }

    /// The frames of `phase`.
    fn of(&self, phase: Phase) -> impl Iterator<Item = &Frame> {
        self.frames.iter().filter(move |f| f.phase == phase)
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
    let over = values.iter().filter(|&&d| d > ALLOTMENT).count();
    let (median, p99, longest) = quantiles(values);
    format!("p99 {p99:?}, longest {longest:?}, median {median:?} ({n} frames, {over} over)")
}

/// Prints what the scenario's frames took (the module's reading).
fn print(c: &Live) {
    let counts = c.fixture.state().cursor_raster_counts();
    println!(
        "M8 live cursor (the sample's ring) on {} outputs: {} frames; settled in {:?} frames; \
         the worker's rasters {} ({} when settled), skipped {}, longest {} µs, walked {} \
         px·item; allotment {ALLOTMENT:?} an output frame",
        c.outputs.len(),
        c.frames.len(),
        c.settled_in,
        counts.rasters,
        c.rasters_settled,
        counts.skipped,
        counts.longest_us,
        counts.walked,
    );
    for (n, _) in c.outputs.iter().enumerate() {
        let all = c.frames.iter().map(|f| f.shares[n]).collect();
        println!("  output {}: {}", n + 1, line(all));
        for phase in Phase::ALL {
            let of: Vec<&Frame> = c.of(phase).collect();
            let drew = of.iter().filter(|f| f.drawn[n]).count();
            let shares = of.iter().map(|f| f.shares[n]).collect();
            println!("    {phase:?}: {} (it drew in {drew})", line(shares));
        }
    }
}

/// What a run must have shown, whatever its build: the press changed the first output's
/// picture, both outputs drew it on the edge, the worker rasterized, and it settled with no
/// output asking for a frame and no raster more.
fn check_ran(c: &Live) {
    let rest = (c.of(Phase::Still).last())
        .and_then(|f| f.picture.clone())
        .expect("the first output draws it still");
    assert!(
        c.of(Phase::Pressing)
            .filter_map(|f| f.picture.as_ref())
            .any(|p| p[..] != rest[..]),
        "the press changes the picture"
    );
    assert!(
        c.of(Phase::Crossing).any(|f| f.drawn.iter().all(|&d| d)),
        "both outputs draw it on their edge"
    );
    assert!(
        c.rasters_settled > 0,
        "the worker rasterized: {:?}",
        c.fixture.state().cursor_raster_counts()
    );
    assert!(c.settled_in.is_some(), "it settles");
    assert!(
        c.of(Phase::Quiet).all(|f| f.animating.iter().all(|&a| !a)),
        "no output asks for a frame once it settled"
    );
    assert_eq!(
        c.fixture.state().cursor_raster_counts().rasters,
        c.rasters_settled,
        "no raster once it settled"
    );
}

/// In any build: the scenario runs through its phases on both outputs and settles (the
/// release run measures).
#[test]
fn a_live_cursors_share_of_the_frames_in_a_short_run() {
    let c = Live::run(Plan::SHORT);
    print(&c);
    check_ran(&c);
}

/// M8 F's release measurement (the module's reading): printed for the record (J-6105); fails
/// only on a scenario that did not run.
#[test]
#[ignore = "M8 F's release measurement: run alone in release under scripts/capped.sh --mem 4G"]
fn a_live_cursors_share_of_the_frames_release() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let c = Live::run(Plan::MEASURED);
    print(&c);
    check_ran(&c);
}
