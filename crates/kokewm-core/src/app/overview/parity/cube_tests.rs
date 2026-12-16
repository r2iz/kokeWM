// SPDX-License-Identifier: GPL-3.0-or-later
//! O4's stage 2 (CUBE): today's cube against the default package's (`overview-default`'s
//! `Cube`, through the app's mapping) in the parity tool, within m7-plan 7's O row: the
//! opening and its motion (the default 350 ms circle, 200 ms linear, 500 ms sigmoid), the drag
//! on both axes (`speed_spin_horiz` ≠ `speed_spin_vert`), the release's page snap and
//! `(shown + page) mod n` with pages either way round and past a whole turn, the wheel
//! (`speed_zoom`, a part of a notch, an axis frame without v120), `light = false`, the
//! background (default and `#102030FF`), the fixed Alt+Ctrl+BTN_LEFT entry, a refusal and the
//! turn back from it, Escape while the button is down, the output's scales 1, 1.25, 1.5 and 2,
//! and rows of 2 to 9 groups.
//!
//! What the contract cannot say is measured by tests of its own (m7-plan 6's O4 notes): the
//! tilt while the cube opens (C1) and a release before it opened (C8), the tilt's limit as a
//! wire float, the refusal's coming forward (OPEN carried on, today's cube starting still),
//! the wheel's ends at a zoom other than 0.1 (C6) and a row of one group (C4).

use std::time::Duration;

use super::diff::{GATE, Report, Row};
use super::run;
use super::scenario::{Known, check_opens, is_map, is_tint};
use super::world::{GroupSpec, Step, Visibility, WindowSpec, World};
use crate::app::overview::modes::sample::default_modes;
use crate::config::{Config, Easing, Rgba8, Timing};
use crate::testkit::fixture::OutputSpec;
use crate::testkit::input_codes::{
    BTN_LEFT, BTN_RIGHT, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
};

/// The output's mode: 1920x1200 at each scale.
const MODE: (i32, i32) = (1920, 1200);

/// The logical px of a page (a quarter turn of four faces) at the default 0.02.
const PAGE: f64 = std::f64::consts::TAU / 4.0 / 0.02;

/// A row of `groups` groups (1..=groups, cells (i − 1, 0)) on one output of `scale` (its wire
/// value), group 1 shown; windows in the first three groups (`c` minimized: a face shows its
/// group's shown windows), and `config` (none: the defaults).
fn world(groups: u32, scale: u32, config: Option<Config>) -> World {
    let window = |name, rect, group, shown| WindowSpec {
        name,
        rect,
        group: Some(group),
        shown,
    };
    let mut windows = vec![
        window("a", (100.0, 100.0, 400.0, 300.0), 1, Visibility::Shown),
        window("b", (200.0, 150.0, 300.0, 200.0), 2, Visibility::Shown),
        window("c", (50.0, 50.0, 200.0, 100.0), 3, Visibility::Minimized),
        window("e", (300.0, 120.0, 250.0, 150.0), 3, Visibility::Shown),
    ];
    windows.retain(|w| w.group.is_some_and(|g| g <= groups));
    World {
        outputs: vec![OutputSpec { mode: MODE, scale }],
        groups: (1..=groups)
            .map(|id| GroupSpec {
                id,
                cell: Some((id - 1, 0)),
                output: None,
            })
            .collect(),
        windows,
        shown: vec![(0, 1)],
        config,
    }
}

/// The output's logical middle at `scale` (wire).
fn middle(scale: u32) -> (f64, f64) {
    let k = f64::from(scale) / 120.0;
    (f64::from(MODE.0) / k / 2.0, f64::from(MODE.1) / k / 2.0)
}

fn sample(name: &str) -> Step {
    Step::Sample {
        name: name.to_owned(),
        probes: Vec::new(),
    }
}

/// Alt, Ctrl and the left button down at `at` (the cube's entry).
fn open_at(at: (f64, f64)) -> Vec<Step> {
    vec![
        Step::Pointer(at.0, at.1),
        Step::Key(KEY_LEFTALT, true),
        Step::Key(KEY_LEFTCTRL, true),
        Step::Button(BTN_LEFT, true),
    ]
}

/// Lets go of the button, then of Ctrl and Alt.
fn let_go() -> Vec<Step> {
    vec![
        Step::Button(BTN_LEFT, false),
        Step::Key(KEY_LEFTCTRL, false),
        Step::Key(KEY_LEFTALT, false),
    ]
}

fn wheel(value: f64, v120: i32) -> Step {
    Step::Wheel { value, v120 }
}

/// The run of `script` in `world`, today's cube against the default package's.
fn compare(world: &World, script: &[Step]) -> Report {
    run(world, script, default_modes(), GATE)
}

/// A turn and its release.
#[derive(Copy, Clone)]
struct Turn {
    /// The output's scale (wire).
    scale: u32,
    /// The opening's length (config.toml's `opening`): the turn starts once it is over.
    opening: u64,
    /// The drag, logical px.
    by: (f64, f64),
    /// The policy's answer to a group asked (40 ms after the release, within its deadline).
    answer: bool,
}

impl Turn {
    fn new(by: (f64, f64)) -> Self {
        Self {
            scale: 180,
            opening: 350,
            by,
            answer: true,
        }
    }
}

/// Opens at the middle and samples the opening; once it opened, drags `turn.by` (in two
/// moves), samples, scrolls a notch back, half a notch forward without v120 and half a notch
/// by v120; lets go and samples the closing, the policy's answer and after.
fn turn_and_let_go(turn: Turn) -> Vec<Step> {
    let (x, y) = middle(turn.scale);
    let (dx, dy) = turn.by;
    let o = turn.opening;
    let mut steps = open_at((x, y));
    steps.extend([
        Step::At(o / 7),
        sample("opening 1/7"),
        Step::At(o / 2),
        sample("opening 1/2"),
        Step::At(o + 50),
        sample("open"),
        Step::Pointer(x + dx / 2.0, y + dy / 2.0),
        Step::At(o + 70),
        sample("half way"),
        Step::Pointer(x + dx, y + dy),
        Step::At(o + 100),
        sample("turned"),
        wheel(15.0, 120),
        Step::At(o + 120),
        sample("a notch back"),
        wheel(-7.5, 0),
        Step::At(o + 140),
        sample("half a notch forward, no v120"),
        wheel(-15.0, -60),
        Step::At(o + 160),
        sample("half a notch by v120"),
    ]);
    let r = o + 250;
    steps.push(Step::At(r));
    steps.extend(let_go());
    steps.extend([
        sample("let go"),
        Step::At(r + 40),
        sample("closing 40"),
        Step::Answer(turn.answer),
        sample("answered"),
        Step::At(r + 100),
        sample("closing 100"),
        Step::At(r + o / 2),
        sample("closing 1/2"),
        Step::At(r + o - 10),
        sample("closing, 10 to go"),
        Step::At(r + o + 60),
        sample("closing past its end"),
        Step::At(r + o + 500),
        sample("after"),
    ]);
    steps
}

/// The rows of `report` past `at` in size (a number's delta), and those with no number.
fn larger(report: &Report, at: f64) -> Vec<&Row> {
    (report.rows.iter())
        .filter(|r| r.delta.is_none_or(|d| d.abs() > at))
        .collect()
}

/// The largest delta of `report`'s rows of `field` (by prefix).
fn largest(report: &Report, field: &str) -> f64 {
    (report.rows.iter())
        .filter(|r| r.field.starts_with(field))
        .filter_map(|r| r.delta)
        .fold(0.0, |m, d| m.max(d.abs()))
}

/// The default values, four groups at 1.5: a turn of 30° and a tilt within its limit, a
/// notch, half a notch without v120 and half a notch by v120; let go on group 1's face (the
/// policy is asked nothing) and the cube comes forward.
#[test]
fn a_turn_within_the_face_shown_is_today_s() {
    let dx = 30f64.to_radians() / 0.02;
    let report = compare(
        &world(4, 180, None),
        &turn_and_let_go(Turn::new((dx, -12.0))),
    );
    assert!(report.passes(), "{report}");
}

/// Let go past half a page: the cube turns to the face nearest the front and asks for its
/// group (`(shown + page) mod n`, the pages reversed), either way round and past whole turns;
/// the policy allows it and the cube comes forward on it.
#[test]
fn a_release_on_another_face_asks_for_its_group_as_today_s() {
    for pages in [1.2, -1.2, 2.8, -5.1, 0.45, -0.55] {
        let report = compare(
            &world(4, 180, None),
            &turn_and_let_go(Turn::new((PAGE * pages, 30.0))),
        );
        assert!(report.passes(), "{pages} pages: {report}");
        assert_eq!(report.samples, 16);
    }
}

/// The policy refuses the group asked: the cube turns back to the group shown from where it
/// is (its spin today's to the page) and comes forward; it is gone once that is over.
#[test]
fn a_refusal_turns_back_to_the_group_shown_as_today_s() {
    for pages in [1.2, -1.2, 2.8, -5.1] {
        let turn = Turn {
            answer: false,
            ..Turn::new((PAGE * pages, 30.0))
        };
        let report = compare(&world(4, 180, None), &turn_and_let_go(turn));
        assert!(report.passes(), "{pages} pages: {report}");
    }
}

/// Escape while the button is down: the cube turns back to the group shown from where it is,
/// asking nothing, and comes forward; letting go of the button after does nothing more.
#[test]
fn escape_while_the_button_is_down_turns_back_as_today_s() {
    let (x, y) = middle(180);
    for pages in [0.7, -1.4] {
        let mut steps = open_at((x, y));
        steps.extend([
            Step::At(400),
            Step::Pointer(x + PAGE * pages, y - 30.0),
            Step::At(500),
            sample("held"),
            Step::Key(KEY_ESC, true),
            Step::Key(KEY_ESC, false),
            sample("escape"),
            Step::At(600),
            sample("escape 100"),
            Step::Pointer(x, y),
            Step::At(700),
            sample("moved after"),
        ]);
        steps.extend(let_go());
        steps.extend([
            Step::At(800),
            sample("let go after"),
            Step::At(840),
            sample("escape 340"),
            Step::At(900),
            sample("escape 400"),
        ]);
        let report = compare(&world(4, 180, None), &steps);
        assert!(report.passes(), "{pages} pages: {report}");
    }
}

/// The wheel while the cube closes moves it no more.
#[test]
fn the_wheel_while_closing_does_nothing_as_today_s() {
    let (x, y) = middle(180);
    let mut steps = open_at((x, y));
    steps.extend([Step::At(400), Step::Pointer(x + PAGE * 1.3, y)]);
    steps.extend(let_go());
    steps.extend([
        Step::At(450),
        sample("closing"),
        wheel(15.0, 120),
        wheel(-30.0, 0),
        Step::At(500),
        sample("scrolled"),
        Step::Answer(true),
        Step::At(600),
        sample("answered"),
    ]);
    let report = compare(&world(4, 180, None), &steps);
    assert!(report.passes(), "{report}");
}

/// The output's scales 1, 1.25, 1.5 and 2.
#[test]
fn every_scale_is_today_s() {
    for scale in [120, 150, 180, 240] {
        let turn = Turn {
            scale,
            ..Turn::new((PAGE * 1.3, -20.0))
        };
        let report = compare(&world(4, scale, None), &turn_and_let_go(turn));
        assert!(report.passes(), "scale {scale}: {report}");
    }
}

/// Rows of 2 to 9 groups (a prism of as many faces), let go a page and a bit away.
#[test]
fn rows_of_two_to_nine_groups_are_today_s() {
    for n in 2..=9 {
        let page = std::f64::consts::TAU / f64::from(n) / 0.02;
        let report = compare(
            &world(n, 180, None),
            &turn_and_let_go(Turn::new((page * 1.1, 10.0))),
        );
        assert!(report.passes(), "{n} groups: {report}");
    }
}

/// config.toml's `[effects.cube]` at values other than the defaults: `speed_spin_horiz` ≠
/// `speed_spin_vert`, `opening` 200 ms linear (and 500 ms sigmoid), `speed_zoom`,
/// `light = false`, `background = #102030FF`; allowed and refused.
#[test]
fn every_config_value_the_cube_reads_is_today_s() {
    let mut config = Config::default();
    let cube = &mut config.effects.cube;
    cube.speed_spin_horiz = 0.03;
    cube.speed_spin_vert = 0.011;
    cube.opening = Timing {
        duration: Duration::from_millis(200),
        curve: Easing::Linear,
    };
    cube.speed_zoom = 0.2;
    cube.light = false;
    cube.background = Rgba8([0x10, 0x20, 0x30, 0xFF]);
    let mut sigmoid = Config::default();
    sigmoid.effects.cube.opening = Timing {
        duration: Duration::from_millis(500),
        curve: Easing::Sigmoid,
    };
    for (name, config, opening) in [("linear", config, 200), ("sigmoid", sigmoid, 500)] {
        for answer in [true, false] {
            let turn = Turn {
                opening,
                answer,
                ..Turn::new((PAGE * 0.8, -20.0))
            };
            let report = compare(&world(4, 180, Some(config.clone())), &turn_and_let_go(turn));
            assert!(report.passes(), "{name}, {answer}: {report}");
        }
    }
}

/// The entry is fixed: Alt, Ctrl and the left button; with Super or Shift too, another
/// button, or Alt alone, neither opens.
#[test]
fn only_alt_ctrl_and_the_left_button_open_it_as_today() {
    let (x, y) = middle(180);
    for (keys, button) in [
        (vec![KEY_LEFTMETA, KEY_LEFTALT, KEY_LEFTCTRL], BTN_LEFT),
        (vec![KEY_LEFTSHIFT, KEY_LEFTALT, KEY_LEFTCTRL], BTN_LEFT),
        (vec![KEY_LEFTALT, KEY_LEFTCTRL], BTN_RIGHT),
        (vec![KEY_LEFTALT], BTN_LEFT),
        (vec![KEY_LEFTCTRL], BTN_LEFT),
    ] {
        let mut steps = vec![Step::Pointer(x, y)];
        steps.extend(keys.iter().map(|&k| Step::Key(k, true)));
        steps.extend([
            Step::Button(button, true),
            Step::At(400),
            sample("pressed"),
            Step::Button(button, false),
        ]);
        steps.extend(keys.iter().rev().map(|&k| Step::Key(k, false)));
        steps.extend([Step::At(500), sample("released")]);
        let report = compare(&world(4, 180, None), &steps);
        assert!(report.passes(), "{keys:?} {button:#x}: {report}");
        assert!(report.samples == 2);
    }
}

/// A release before the cube opened, without a tilt: it comes forward from where it is, as
/// today's (its closing starts still: today's `Pose::towards`).
#[test]
fn a_release_before_it_opened_is_today_s() {
    let (x, y) = middle(180);
    let mut steps = open_at((x, y));
    steps.extend([
        Step::At(100),
        Step::Pointer(x + PAGE * 1.3, y),
        Step::At(150),
        sample("turned while opening"),
        Step::At(200),
    ]);
    steps.extend(let_go());
    steps.extend([
        sample("let go while opening"),
        Step::At(240),
        Step::Answer(true),
        Step::At(300),
        sample("closing 100"),
        Step::At(450),
        sample("closing 250"),
        Step::At(600),
        sample("after"),
    ]);
    let report = compare(&world(4, 180, None), &steps);
    assert!(report.passes(), "{report}");
}

/// C1's known classes: the `map` rows and the `tint` rows, each held to its bound (measured
/// in CP-M7-4, with headroom: CX13-3).
fn c1_known(
    (map, map_bound): (fn(&Row) -> bool, f64),
    (tint, tint_bound): (fn(&Row) -> bool, f64),
) -> [Known; 2] {
    [
        Known {
            class: "C1 the tilt's map is OPEN times today's",
            rows: map,
            bound: Some(map_bound),
        },
        Known {
            class: "C1 the tilt's light is OPEN times today's",
            rows: tint,
            bound: Some(tint_bound),
        },
    ]
}

/// C1 (recorded; the contract cannot say it): the frame's tilt is `−DRAG_Y × OPEN`, so a
/// drag down while the cube opens tilts it OPEN times as much as today's until it opened (a
/// frame has no phase to tell an opening from a closing, and the closing's tilt must come back
/// with OPEN); released once it opened, its closing is today's (a release before it opened:
/// [`c1_a_tilt_released_while_it_opens_closes_open_times_today_s`]).
#[test]
fn c1_the_tilt_while_it_opens_is_open_times_today_s() {
    let (x, y) = middle(180);
    let mut steps = open_at((x, y));
    steps.extend([
        Step::At(50),
        Step::Pointer(x + 40.0, y + 30.0),
        Step::At(100),
        sample("opening 100"),
        Step::At(300),
        sample("opening 300"),
        Step::At(360),
        sample("open"),
    ]);
    steps.extend(let_go());
    steps.extend([
        Step::At(500),
        sample("closing 140"),
        Step::At(800),
        sample("after"),
    ]);
    let report = compare(&world(4, 180, None), &steps);
    // Measured: maps 237.6, lights 0.0596.
    let known = c1_known(
        (|r| r.step.starts_with("opening") && is_map(r), 250.0),
        (|r| r.step.starts_with("opening") && is_tint(r), 0.065),
    );
    let _ = check_opens("C1", &report, &known, &["opening 100", "open"]);
    // At 100 ms of 350 (OPEN ≈ 0.69), a tilt of 0.6 rad short by ~0.19 rad.
    assert!(largest(&report, "map") > 1.0, "{report}");
}

/// C1 (CX13-5; recorded): a tilt released before the cube opened keeps the OPEN-scaled tilt
/// through the closing: OPEN runs back from where it was (`−DRAG_Y × OPEN` from `p`), today's
/// from its whole tilt. Telling the two apart needs the phase symbol (the user's E1/C1 item).
#[test]
fn c1_a_tilt_released_while_it_opens_closes_open_times_today_s() {
    let (x, y) = middle(180);
    let mut steps = open_at((x, y));
    steps.extend([
        Step::At(100),
        Step::Pointer(x + 10.0, y + 30.0),
        Step::At(150),
        sample("opening 150"),
        Step::At(200),
    ]);
    steps.extend(let_go());
    steps.extend([
        sample("closing 0"),
        Step::At(300),
        sample("closing 100"),
        Step::At(450),
        sample("closing 250"),
        Step::At(800),
        sample("after"),
    ]);
    let report = compare(&world(4, 180, None), &steps);
    // Measured: maps 103.4, lights 0.0636.
    fn moving(r: &Row) -> bool {
        r.step.starts_with("opening") || r.step.starts_with("closing")
    }
    let known = c1_known(
        (|r| moving(r) && is_map(r), 110.0),
        (|r| moving(r) && is_tint(r), 0.07),
    );
    let _ = check_opens("C1 released early", &report, &known, &["opening 150"]);
    assert!(
        (report.rows.iter()).any(|r| r.step.starts_with("closing") && is_map(r)),
        "the difference goes on through the closing: {report}"
    );
}

/// The tilt's limit is a wire float (`OverviewDrag.min_y`/`max_y`: ±π/4 as f32, 2.2e-8 rad
/// past today's f64): at the limit, and after moving back from it, the maps are within 1e-4
/// of today's and the lights within 1e-6 (recorded; the contract cannot say π/4 in f64).
#[test]
fn the_tilt_s_limit_is_today_s_within_a_wire_float() {
    let report = compare(
        &world(4, 180, None),
        &turn_and_let_go(Turn::new((10.0, 300.0))),
    );
    println!("tilt's limit: {report}");
    assert!(
        larger(&report, 1e-4).is_empty() && largest(&report, "tint") <= 1e-6,
        "{report}"
    );
    let mut back = turn_and_let_go(Turn::new((10.0, 300.0)));
    let (x, y) = middle(180);
    let at = back
        .iter()
        .position(|s| matches!(s, Step::Sample { name, .. } if name == "turned"))
        .expect("the turn");
    back.insert(at, Step::Pointer(x + 10.0, y + 280.0));
    let report = compare(&world(4, 180, None), &back);
    println!("moved back from the tilt's limit: {report}");
    assert!(
        larger(&report, 1e-4).is_empty() && largest(&report, "tint") <= 1e-6,
        "{report}"
    );
}

/// The wheel's ends: with the default zoom (0.1) today's [−1.5, 10] within a wire float
/// (`OverviewWheel.max` 9.9 as f32 leaves the zoom 3.8e-7 short of 10: the maps within 1e-4,
/// recorded with the tilt's limit); C6 (recorded): at another zoom the declared wheel's range
/// ([−1.6, 9.9], a constant) leaves the cube short of today's ends by the zoom's distance
/// from 0.1.
#[test]
fn the_wheel_s_ends_are_today_s_at_the_default_zoom() {
    let (x, y) = middle(180);
    let mut steps = open_at((x, y));
    steps.extend([
        Step::At(400),
        wheel(0.0, -120 * 40),
        Step::At(420),
        sample("all the way forward"),
        wheel(0.0, 120 * 200),
        Step::At(440),
        sample("all the way back"),
        wheel(0.0, -120 * 3),
        Step::At(460),
        sample("three notches forward"),
    ]);
    let report = compare(&world(4, 180, None), &steps);
    println!("the wheel's ends: {report}");
    assert!(
        larger(&report, 1e-4).is_empty()
            && (report.rows.iter()).all(|r| r.step != "all the way forward"),
        "{report}"
    );
    let mut config = Config::default();
    config.effects.cube.zoom = 0.5;
    let report = compare(&world(4, 180, Some(config)), &steps);
    let c6 = Known {
        class: "C6 the wheel's ends at zoom 0.5",
        rows: |r| r.step != "all the way back" && is_map(r),
        bound: Some(C6_MAP),
    };
    let tallies = check_opens("C6, zoom 0.5", &report, &[c6], &["all the way forward"]);
    assert!(
        tallies[0].rows > 0,
        "the recorded difference shows: {report}"
    );
}

/// C6's bound on a map entry, measured in CP-M7-4 (136.5) with headroom (CX13-3).
const C6_MAP: f64 = 145.0;

/// C4 (recorded; the contract has no least count of items): a row of one group: today's cube
/// does not open (the press is the client's), the declared one opens on its one face.
#[test]
fn c4_a_row_of_one_group_opens_the_declared_cube_alone() {
    let report = compare(
        &world(1, 180, None),
        &turn_and_let_go(Turn::new((PAGE * 0.3, 10.0))),
    );
    println!("C4: {report}");
    let phases = report.rows.iter().filter(|r| r.field == "phase").count();
    assert!(phases >= 10, "{report}");
    assert!(
        (report.rows.iter()).all(|r| r.rust == "inactive"
            || r.rust == "None"
            || r.rust == "-"
            || r.field == "asked"),
        "{report}"
    );
}

/// Let go while the pointer still moves (the release's velocity is not 0): the default cube's
/// snap is timed (config.toml's `opening`), which starts still from where it is let go, as
/// today's `Pose::towards`; the same with 200 ms linear.
#[test]
fn a_release_while_moving_is_today_s() {
    let mut linear = Config::default();
    linear.effects.cube.opening = Timing {
        duration: Duration::from_millis(200),
        curve: Easing::Linear,
    };
    for config in [None, Some(linear)] {
        let (x, y) = middle(180);
        let mut steps = open_at((x, y));
        steps.extend([
            Step::At(400),
            Step::Pointer(x + PAGE * 0.4, y),
            Step::At(410),
            Step::Pointer(x + PAGE * 0.9, y + 5.0),
            Step::At(420),
            Step::Pointer(x + PAGE * 1.4, y + 10.0),
        ]);
        steps.extend(let_go());
        steps.extend([
            sample("let go moving"),
            Step::At(460),
            Step::Answer(true),
            sample("snapping"),
            Step::At(560),
            sample("snapping 140"),
            Step::At(900),
            sample("after"),
        ]);
        let report = compare(&world(4, 180, config), &steps);
        assert!(report.passes(), "{report}");
    }
}

// --- The verifier's scenarios (O4 stage 2, CUBE-cube). ---

/// `config` with `[effects.cube] opening` at `ms` of `curve`.
fn opening(ms: u64, curve: Easing) -> Config {
    let mut config = Config::default();
    config.effects.cube.opening = Timing {
        duration: Duration::from_millis(ms),
        curve,
    };
    config
}

/// An answer that comes after the closing ended (a short `opening`): a refusal turns the
/// cube back to the group shown at rest over its opening, as today's `cube_back` from the
/// pose it closed to; an allowed one ends it at once.
#[test]
fn a_refusal_after_the_closing_ended_turns_back_as_today_s() {
    for (ms, curve) in [
        (30, Easing::Linear),
        (60, Easing::Circle),
        (0, Easing::Linear),
    ] {
        for answer in [false, true] {
            let (x, y) = middle(180);
            let mut steps = open_at((x, y));
            steps.extend([Step::At(400), Step::Pointer(x + PAGE * 1.3, y)]);
            steps.extend(let_go());
            steps.extend([
                sample("let go"),
                Step::At(480),
                sample("closed, waiting"),
                Step::Answer(answer),
                sample("answered"),
                Step::At(480 + ms / 3),
                sample("1/3 after the answer"),
                Step::At(480 + 2 * ms / 3),
                sample("2/3 after the answer"),
                Step::At(480 + ms + 60),
                sample("after"),
            ]);
            let report = compare(&world(4, 180, Some(opening(ms, curve))), &steps);
            assert!(report.passes(), "{ms} ms, {answer}: {report}");
        }
    }
}

/// No answer at all: kokeWM drops it at its deadline (100 ms) as a refusal, mid-closing
/// with the default opening and after the closing ended with a short one.
#[test]
fn an_answer_dropped_at_its_deadline_turns_back_as_today_s() {
    for config in [None, Some(opening(40, Easing::Linear))] {
        let (x, y) = middle(180);
        let mut steps = open_at((x, y));
        steps.extend([Step::At(400), Step::Pointer(x - PAGE * 1.3, y)]);
        steps.extend(let_go());
        steps.extend([
            sample("let go"),
            Step::At(480),
            sample("waiting"),
            Step::At(505),
            sample("dropped"),
            Step::At(520),
            sample("dropped 15"),
            Step::At(600),
            sample("dropped 95"),
            Step::At(1000),
            sample("after"),
        ]);
        let report = compare(&world(4, 180, config.clone()), &steps);
        assert!(report.passes(), "{config:?}: {report}");
    }
}

/// Escape while the cube still opens (turned, not tilted): it turns back and comes forward
/// from where it is, asking nothing.
#[test]
fn escape_while_it_opens_turns_back_as_today_s() {
    let (x, y) = middle(180);
    for pages in [0.6, -1.3] {
        let mut steps = open_at((x, y));
        steps.extend([
            Step::At(60),
            Step::Pointer(x + PAGE * pages, y),
            Step::At(120),
            sample("turned while opening"),
        ]);
        steps.extend(press_escape());
        steps.extend([
            sample("escape"),
            Step::At(200),
            sample("escape 80"),
            Step::At(400),
            sample("escape 280"),
        ]);
        steps.extend(let_go());
        steps.extend([Step::At(600), sample("after")]);
        let report = compare(&world(4, 180, None), &steps);
        assert!(report.passes(), "{pages} pages: {report}");
    }
}

fn press_escape() -> [Step; 2] {
    [Step::Key(KEY_ESC, true), Step::Key(KEY_ESC, false)]
}

/// `[effects.cube] zoom` other than 0.1, the wheel kept within its reach (C6 is its ends):
/// the opening, the turn, the wheel's steps, the closing are today's.
#[test]
fn a_zoom_other_than_the_default_is_today_s_within_the_wheel_s_reach() {
    for zoom in [0.5, -1.0, -1.5, 3.0] {
        let mut config = Config::default();
        config.effects.cube.zoom = zoom;
        for answer in [true, false] {
            let turn = Turn {
                answer,
                ..Turn::new((PAGE * 1.2, -20.0))
            };
            let report = compare(&world(4, 180, Some(config.clone())), &turn_and_let_go(turn));
            assert!(report.passes(), "zoom {zoom}, {answer}: {report}");
        }
    }
}

/// A background with an alpha below 1: premultiplied as today's. A background of no alpha at
/// all: today's draws a cover of (0, 0, 0, 0), the declared one none (the same pixels: neither
/// is opaque, so what is behind is drawn either way); only the copy's `drawn` row says it.
#[test]
fn a_translucent_background_is_today_s() {
    let script = turn_and_let_go(Turn::new((PAGE * 0.2, 0.0)));
    for rgba in [[0x10, 0x20, 0x30, 0x80], [0xFF, 0xFF, 0xFF, 0x01]] {
        let mut config = Config::default();
        config.effects.cube.background = Rgba8(rgba);
        let report = compare(&world(4, 180, Some(config)), &script);
        assert!(report.passes(), "{rgba:?}: {report}");
    }
    let mut config = Config::default();
    config.effects.cube.background = Rgba8([0; 4]);
    let report = compare(&world(4, 180, Some(config)), &script);
    assert!(
        (report.rows.iter()).all(|r| r.node.ends_with("background")
            && r.field == "drawn"
            && r.rust == "Some([0.0, 0.0, 0.0, 0.0])"
            && r.declared == "None"),
        "{report}"
    );
}

/// The entry's press must be the first button down (today's `begin_cube`), over an output
/// whose shown group is on a row: with the right button already down, or the shown group off
/// the grid, neither opens.
#[test]
fn the_entry_needs_the_first_press_on_a_row_as_today_s() {
    let (x, y) = middle(180);
    let mut steps = vec![
        Step::Pointer(x, y),
        Step::Button(BTN_RIGHT, true),
        Step::Key(KEY_LEFTALT, true),
        Step::Key(KEY_LEFTCTRL, true),
        Step::Button(BTN_LEFT, true),
        Step::At(400),
        sample("pressed with the right button down"),
        Step::Button(BTN_LEFT, false),
        Step::Button(BTN_RIGHT, false),
    ];
    steps.extend([
        Step::Key(KEY_LEFTCTRL, false),
        Step::Key(KEY_LEFTALT, false),
        Step::At(500),
        sample("released"),
    ]);
    let report = compare(&world(4, 180, None), &steps);
    assert!(report.passes(), "{report}");
    let mut off = world(4, 180, None);
    off.groups[0].cell = None;
    let report = compare(&off, &turn_and_let_go(Turn::new((PAGE * 1.2, 0.0))));
    assert!(report.passes(), "off the grid: {report}");
}

/// `speed_spin_vert` far from `speed_spin_horiz` with a drag past the tilt's limit: within
/// the wire float's measure (the tilt's limit test) of today's, a release on another face.
#[test]
fn the_tilt_s_limit_at_another_speed_is_today_s_within_a_wire_float() {
    let mut config = Config::default();
    config.effects.cube.speed_spin_horiz = 0.007;
    config.effects.cube.speed_spin_vert = 0.05;
    let page = std::f64::consts::TAU / 4.0 / 0.007;
    for dy in [300.0, -300.0] {
        let report = compare(
            &world(4, 180, Some(config.clone())),
            &turn_and_let_go(Turn::new((page * 1.3, dy))),
        );
        assert!(
            larger(&report, 1e-4).is_empty() && largest(&report, "tint") <= 1e-6,
            "{dy}: {report}"
        );
    }
}

/// Two outputs, the cube on the second (its own row of three groups), the pointer there.
#[test]
fn the_cube_on_a_second_output_is_today_s() {
    let mut w = world(4, 180, None);
    w.outputs.push(OutputSpec {
        mode: MODE,
        scale: 150,
    });
    for g in &mut w.groups {
        g.output = Some(0);
    }
    w.groups.extend((5..=7).map(|id| GroupSpec {
        id,
        cell: Some((id - 5, 0)),
        output: Some(1),
    }));
    w.shown.push((1, 6));
    let x0 = f64::from(MODE.0) / 1.5;
    let report = compare(
        &w,
        &turn_and_let_go(Turn {
            scale: 150,
            ..Turn::new((PAGE * 1.2, 10.0))
        })
        .into_iter()
        .map(|s| match s {
            Step::Pointer(px, py) => Step::Pointer(px + x0, py),
            s => s,
        })
        .collect::<Vec<_>>(),
    );
    assert!(report.passes(), "{report}");
}

/// The steps of a cube open on group 1 whose output the policy turns to group 2 of its own
/// accord at 400 ms (the row is the same, so it stays open), the cube then on group 2's face,
/// and `end`.
fn shown_turns_to_group_2(end: Vec<Step>) -> Vec<Step> {
    let (x, y) = middle(180);
    let mut steps = open_at((x, y));
    steps.extend([
        Step::At(400),
        Step::ShowGroup(0, 2),
        sample("group 2 shown"),
        Step::Pointer(x - PAGE * 1.1, y),
        Step::At(450),
        sample("on group 2's face"),
    ]);
    steps.extend(end);
    steps.extend([
        sample("the end"),
        Step::At(600),
        sample("closing"),
        Step::At(800),
        sample("closing 2"),
        Step::At(1400),
        sample("after"),
    ]);
    steps
}

/// The policy shows group 2 while the cube is open: let go on group 2's face, which the
/// output shows now: the cube stays on it and asks nothing, as today's (the declared mode
/// closes on the group shown, not back to group 1's face).
#[test]
fn let_go_on_the_group_the_policy_showed_meanwhile_stays_as_today_s() {
    let report = compare(&world(4, 180, None), &shown_turns_to_group_2(let_go()));
    assert!(report.passes(), "{report}");
}

/// Recorded (the freeze's "the choice goes back to the one at the open"): after the policy
/// showed group 2 while the cube is open, Escape, or a refusal of group 3, turns today's cube
/// to group 2's face (the group the output shows: `cube_back`), the declared one to group 1's
/// (the item chosen at the open, as today's expo): the face that comes forward differs from
/// the closing's start to its end; the mode ends on group 2 on both.
#[test]
fn escape_or_a_refusal_after_the_policy_showed_another_group_turns_to_the_one_at_the_open() {
    let (x, y) = middle(180);
    let escape = {
        let mut s = press_escape().to_vec();
        s.extend(let_go());
        s
    };
    let refused = {
        let mut s = vec![Step::Pointer(x - PAGE * 2.0, y), Step::At(470)];
        s.extend(let_go());
        s.extend([Step::At(510), Step::Answer(false)]);
        s
    };
    for (name, end) in [("escape", escape), ("refused group 3", refused)] {
        let report = compare(&world(4, 180, None), &shown_turns_to_group_2(end));
        println!("{name}: {report}");
        assert!(!report.passes(), "{name}");
        assert!(
            (report.rows.iter()).all(|r| r.step.starts_with("closing") && r.field == "part"),
            "{name}: {report}"
        );
    }
}

/// The wheel while the cube still opens moves it back or forward as today's (fix (c) keeps
/// the opening's wheel): whole notches, a part of one without v120.
#[test]
fn the_wheel_while_it_opens_is_today_s() {
    let (x, y) = middle(180);
    let mut steps = open_at((x, y));
    steps.extend([
        Step::At(50),
        wheel(0.0, 240),
        Step::At(100),
        sample("two notches back while opening"),
        wheel(-22.5, 0),
        Step::At(200),
        sample("a notch and a half forward while opening"),
        Step::At(400),
        sample("open"),
    ]);
    steps.extend(let_go());
    steps.extend([
        Step::At(600),
        sample("closing"),
        Step::At(900),
        sample("after"),
    ]);
    let report = compare(&world(4, 180, None), &steps);
    assert!(report.passes(), "{report}");
}

// --- CP-M7-4 (J-7005): a policy's own cube whose OPEN is a spring. ---

/// The default package's cube as a policy's own mode whose OPEN is a stiff spring (response
/// 0.05 s, critically damped: at rest some 75 ms after it starts), its snap still config.toml's
/// 350 ms circle.
fn spring_cube() -> Vec<koke_policy::contract::Command> {
    use koke_policy::contract::ui::{UiAnimation, UiSpring};
    use koke_policy::contract::{Command, OverviewSource};
    let mut cube = (default_modes().into_iter())
        .find(|m| {
            m.body
                .as_ref()
                .is_some_and(|b| b.source == OverviewSource::GroupRow)
        })
        .expect("the default package's cube");
    cube.default_package = false;
    let body = cube.body.as_mut().expect("a body");
    body.open_animation = Some(UiAnimation::Spring(UiSpring {
        response: 0.05,
        damping_fraction: 1.0,
    }));
    body.open_animation_from_config = None;
    vec![
        Command::ResetDeclarations,
        Command::DeclareOverview(Box::new(cube)),
    ]
}

/// Whether a mode shows on `side`, and the open declared mode's OPEN and DRAG_X at `t`.
fn shown_open_drag(
    side: &super::world::Side,
    t: koke_time::MonoTime,
) -> (bool, Option<(f64, f64)>) {
    let state = side.fixture.state();
    let open = (state.open_declared(side.fixture.output_id()))
        .map(|open| open.state_at(t))
        .map(|s| (s.open, s.drag_x));
    (state.overview_shown().is_some(), open)
}

/// J-7005: a spring's OPEN comes to rest at 0 long before the page snap does, and a refusal
/// that comes after it (OPEN 0 → 0 is at rest at once) or an allowed answer while the snap
/// still moves closed the mode with the cube still turned (its DRAG_X is not multiplied by
/// OPEN): a jump from a turned face to the desktop. The close waits for the snap too, as
/// today's cube closes once its whole pose comes to rest (`cube_step`).
#[test]
fn a_spring_open_s_close_waits_for_the_page_snap() {
    use koke_time::Clock as _;
    let start = crate::app::clock::MonotonicClock.now();
    let pin = crate::app::clock::pinned::Pin::at(start);
    let at = |ms| super::world::after(start, ms);
    let (x, y) = middle(180);
    for allow in [false, true] {
        let mut side = super::world::Side::new(&world(4, 180, None), spring_cube(), start);
        let take = |side: &mut super::world::Side, steps: &[Step]| {
            for step in steps {
                if let Step::At(ms) = step {
                    pin.set(at(*ms));
                }
                side.step(step);
            }
        };
        let mut steps = open_at((x, y));
        steps.extend([
            Step::At(400),
            Step::Pointer(x + PAGE * 1.3, y),
            Step::At(600),
        ]);
        steps.extend(let_go());
        take(&mut side, &steps);
        // The release snaps from 1.3 pages to 1 over 350 ms (to 950); OPEN is at rest by some
        // 675, and the answer comes within its deadline (100 ms).
        let answer = 695;
        take(&mut side, &[Step::At(answer)]);
        let (shown, Some((open, _))) = shown_open_drag(&side, at(answer)) else {
            panic!("{allow}: still open, waiting for the answer");
        };
        assert!(
            shown && open.abs() < 1e-3,
            "{allow}: OPEN at rest at 0: {open}"
        );
        take(&mut side, &[Step::Answer(allow)]);
        // An allowed answer: the snap to page 1 ends at 950. A refusal: back to page 0 from
        // where it is over 350 ms, to 1045.
        let (mid, end) = if allow { (900, 950) } else { (870, 1045) };
        take(&mut side, &[Step::At(mid)]);
        let (shown, drag) = shown_open_drag(&side, at(mid));
        assert!(shown, "{allow}: the snap still moves at {mid}: {drag:?}");
        let turned = drag.expect("open").1;
        let page = std::f64::consts::TAU / 4.0;
        assert!(
            turned.abs() > 1e-3 && (turned.abs() - page).abs() > 1e-3,
            "{allow}: on its way: {turned}"
        );
        take(&mut side, &[Step::At(end + 20)]);
        assert_eq!(
            shown_open_drag(&side, at(end + 20)),
            (false, None),
            "{allow}: gone once the snap rests"
        );
    }
}
