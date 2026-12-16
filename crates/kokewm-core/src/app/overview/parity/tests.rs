// SPDX-License-Identifier: GPL-3.0-or-later
//! The parity tool's own tests: the comparison on hand-built copies (L0), and a run of
//! today's expo against a synthetic declared mode built here that lays its tiles out as the
//! expo does at rest (L2): equal at rest (lit at once, or by a driven value that heads for the
//! choice from the input's time), one injected difference (a tile moved by a physical pixel)
//! is found and told by its row, and a declared side that shows today's mode (its mode not
//! taken) does not pass.

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::ui::UiAnimation;
use koke_policy::contract::{
    ActivationSource, AnimationSpec, BindingFlags, DeclareOverview, Effect, EffectPrecision,
    GroupSwitchCause, IrProgram, IrSymbol, OverviewAction, OverviewBody, OverviewClosing,
    OverviewEntry, OverviewInput, OverviewModeId, OverviewNode, OverviewOpener, OverviewSource,
    OverviewSymbol, OverviewTrigger, OverviewValue, OverviewView, SnapEdge,
};

use super::copy::{Answer, Copy, InPlaceCopy, OutputCopy, Part, Shows};
use super::diff::{GATE, Report};
use super::run;
use super::scenario::{Known, check, check_opens, is_map};
use super::world::{GroupSpec, Step, Visibility, WindowSpec, World};
use crate::app::overview::declared::check::{ENTRY, TARGET_ENTRY};
use crate::app::overview::expo::{Layout, OFFSET};
use crate::fx::declared::kir::Kir;
use crate::testkit::fixture::OutputSpec;
use crate::testkit::input_codes::{BTN_LEFT, KEY_E, KEY_ENTER, KEY_LEFTMETA, KEY_RIGHT};

// --- L0: the comparison. ---

fn part(shows: Shows, x: f64, bounds: [f64; 4]) -> Part {
    Part {
        shows,
        map: [[1.0, 0.0, x], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        tint: [1.0, 1.0, 1.0, 1.0],
        bounds: Some(bounds),
    }
}

fn copy_of(parts: Vec<Part>) -> Copy {
    Copy {
        phase: "Active on output 0".to_owned(),
        declared: None,
        outputs: vec![OutputCopy {
            background: Some([0.1, 0.1, 0.1, 1.0]),
            parts,
            dimmed: Vec::new(),
            windows: Vec::new(),
        }],
        in_place: None,
        hits: vec![((1.0, 2.0), Answer::default())],
        asked: Vec::new(),
    }
}

fn thumbnail(name: &str) -> Shows {
    Shows::Thumbnail(name.to_owned())
}

/// Equal copies make no row; a map entry past 1e-6 and a tint past 1e-9 do, within them none.
#[test]
fn the_comparison_holds_the_gate_s_tolerances() {
    let a = copy_of(vec![part(thumbnail("a"), 10.0, [0.0, 0.0, 5.0, 5.0])]);
    let mut report = Report::default();
    report.compare("same", &a, &a.clone(), GATE);
    assert!(report.passes(), "{report}");

    let mut near = a.clone();
    near.outputs[0].parts[0].map[0][2] += 5e-7;
    near.outputs[0].parts[0].tint[3] -= 5e-10;
    report.compare("near", &a, &near, GATE);
    assert!(report.passes(), "{report}");

    let mut far = a.clone();
    far.outputs[0].parts[0].map[0][2] += 2e-6;
    far.outputs[0].parts[0].tint[0] = 0.7;
    report.compare("far", &a, &far, GATE);
    let map = report.rows_of("far", "map[0][2]");
    assert_eq!(map.len(), 1, "{report}");
    assert_eq!(map[0].node, "o0 thumbnail a #0");
    assert!((map[0].delta.expect("a number") - 2e-6).abs() < 1e-12);
    assert_eq!(report.rows_of("far", "tint r").len(), 1);
    assert_eq!(report.rows.len(), 2, "{report}");
}

/// A part drawn on one side alone is a row; so is an order that differs where two parts
/// overlap, and not where they do not; the background, the phase, what was asked and a hit's
/// answer are compared too.
#[test]
fn the_comparison_finds_parts_order_and_the_rest() {
    let a = copy_of(vec![
        part(thumbnail("a"), 0.0, [0.0, 0.0, 10.0, 10.0]),
        part(thumbnail("b"), 0.0, [5.0, 5.0, 15.0, 15.0]),
        part(thumbnail("c"), 0.0, [50.0, 50.0, 60.0, 60.0]),
        part(Shows::Panels, 0.0, [0.0, 0.0, 100.0, 100.0]),
    ]);
    let mut b = copy_of(vec![
        part(thumbnail("b"), 0.0, [5.0, 5.0, 15.0, 15.0]),
        part(thumbnail("a"), 0.0, [0.0, 0.0, 10.0, 10.0]),
        part(Shows::Panels, 0.0, [0.0, 0.0, 100.0, 100.0]),
        part(thumbnail("d"), 0.0, [70.0, 70.0, 80.0, 80.0]),
    ]);
    b.outputs[0].background = None;
    b.phase = "Opening on output 0".to_owned();
    b.asked = vec!["group 2 on output 0 (Expo)".to_owned()];
    b.hits[0].1.click = "show group 2".to_owned();
    let mut report = Report::default();
    report.compare("s", &a, &b, GATE);
    let order = report.rows_of("s", "order");
    assert_eq!(order.len(), 1, "{report}");
    assert_eq!(order[0].node, "o0 thumbnail a #0 / o0 thumbnail b #0");
    assert_eq!(order[0].rust, "thumbnail a over thumbnail b");
    assert_eq!(order[0].declared, "thumbnail b over thumbnail a");
    let parts: Vec<(&str, &str, &str)> = (report.rows_of("s", "part").into_iter())
        .map(|r| (r.node.as_str(), r.rust.as_str(), r.declared.as_str()))
        .collect();
    assert_eq!(
        parts,
        [
            ("o0 thumbnail c #0", "drawn", "-"),
            ("o0 thumbnail d #0", "-", "drawn")
        ]
    );
    assert_eq!(report.rows_of("s", "drawn").len(), 1, "the background");
    assert_eq!(report.rows_of("s", "phase").len(), 1);
    assert_eq!(report.rows_of("s", "asked").len(), 1);
    assert_eq!(report.rows_of("s", "click").len(), 1);
    let table = report.to_string();
    assert!(
        table.contains("| step | node | field | Rust | declared | delta |"),
        "{table}"
    );
    assert!(
        table.contains("| s | o0 thumbnail a #0 / o0 thumbnail b #0 | order |"),
        "{table}"
    );
}

/// A tool's fault cannot pass two different copies: a map entry, a tint or a background
/// that is not a number (or is infinite) on one side, a side that draws nothing, and the
/// windows in place on one side alone are rows, either way round.
#[test]
fn what_is_not_a_number_or_drawn_on_one_side_alone_is_a_row() {
    let a = copy_of(vec![part(thumbnail("a"), 10.0, [0.0, 0.0, 5.0, 5.0])]);
    let mut nan = a.clone();
    nan.outputs[0].parts[0].map[1][1] = f64::NAN;
    nan.outputs[0].parts[0].tint[2] = f64::NAN;
    nan.outputs[0].background = Some([f64::NAN, 0.1, 0.1, 1.0]);
    let mut report = Report::default();
    report.compare("nan", &a, &nan, GATE);
    assert_eq!(report.rows_of("nan", "map[1][1]").len(), 1, "{report}");
    assert_eq!(report.rows_of("nan", "tint b").len(), 1, "{report}");
    assert_eq!(report.rows_of("nan", "r").len(), 1, "{report}");
    report.compare("nan2", &nan, &a, GATE);
    assert_eq!(report.rows_of("nan2", "map[1][1]").len(), 1, "{report}");
    let empty = copy_of(Vec::new());
    report.compare("empty", &a, &empty, GATE);
    assert_eq!(report.rows_of("empty", "part").len(), 1, "{report}");
    report.compare("empty2", &empty, &a, GATE);
    assert_eq!(report.rows_of("empty2", "part").len(), 1, "{report}");
    let in_place = |alpha: f64| InPlaceCopy {
        alphas: vec![("b".to_owned(), alpha)],
        front: Some("a".to_owned()),
    };
    let mut emph = a.clone();
    emph.in_place = Some(in_place(0.5));
    report.compare("emph", &a, &emph, GATE);
    assert_eq!(report.rows_of("emph", "shown").len(), 1, "{report}");
    let mut emph2 = emph.clone();
    emph2.in_place = Some(in_place(0.5 + 2e-9));
    report.compare("emph2", &emph, &emph2, GATE);
    assert_eq!(report.rows_of("emph2", "b").len(), 1, "{report}");
    let mut emph3 = emph.clone();
    emph3.in_place = Some(InPlaceCopy {
        front: None,
        ..in_place(0.5)
    });
    report.compare("emph3", &emph, &emph3, GATE);
    assert_eq!(report.rows_of("emph3", "front").len(), 1, "{report}");
    let mut inf = a.clone();
    inf.outputs[0].parts[0].map[0][0] = f64::INFINITY;
    report.compare("inf", &a, &inf, GATE);
    assert_eq!(report.rows_of("inf", "map[0][0]").len(), 1, "{report}");
}

/// CX13-1: a report of no sample does not pass; outputs or hits on one side alone, and hits
/// at other points, are rows (either way round), not left out of the comparison.
#[test]
fn no_sample_and_one_sided_outputs_or_hits_do_not_pass() {
    assert!(!Report::default().passes(), "no sample");
    let a = copy_of(vec![part(thumbnail("a"), 10.0, [0.0, 0.0, 5.0, 5.0])]);
    let mut no_outputs = a.clone();
    no_outputs.outputs.clear();
    let mut no_hits = a.clone();
    no_hits.hits.clear();
    let mut moved = a.clone();
    moved.hits[0].0 = (3.0, 4.0);
    for (name, other) in [
        ("outputs", &no_outputs),
        ("hits", &no_hits),
        ("probe", &moved),
    ] {
        for (x, y) in [(&a, other), (other, &a)] {
            let mut report = Report::default();
            report.compare(name, x, y, GATE);
            assert!(!report.passes(), "{name}: {report}");
        }
    }
}

/// CX13-1: a scenario of no sample fails.
#[test]
#[should_panic(expected = "no sample")]
fn a_scenario_of_no_sample_fails() {
    let _ = check("none", &Report::default(), &[]);
}

/// CX13-1: a sample a scenario names as open fails when either side shows no mode, though
/// both being inactive is no difference.
#[test]
fn a_scenario_s_open_samples_show_a_mode_on_both_sides() {
    let open = copy_of(Vec::new());
    let mut closed = open.clone();
    closed.phase = "inactive".to_owned();
    let mut report = Report::default();
    report.compare("open", &open, &open, GATE);
    report.compare("closed", &closed, &closed, GATE);
    assert!(report.passes(), "{report}");
    let _ = check_opens("s", &report, &[], &["open"]);
    let closed_s = std::panic::catch_unwind(|| check_opens("s", &report, &[], &["closed"]));
    assert!(closed_s.is_err(), "a closed sample named open");
}

/// CX13-2: the same NaN or infinity on both sides is a row (a number the gate cannot hold), and
/// a known class's bound holds a one-sided NaN row out.
#[test]
fn the_same_nan_or_infinity_on_both_sides_is_a_row() {
    let a = copy_of(vec![part(thumbnail("a"), 10.0, [0.0, 0.0, 5.0, 5.0])]);
    for bad in [f64::NAN, f64::INFINITY] {
        let mut x = a.clone();
        x.outputs[0].parts[0].map[0][2] = bad;
        let mut report = Report::default();
        report.compare("both", &x, &x.clone(), GATE);
        assert_eq!(
            report.rows_of("both", "map[0][2]").len(),
            1,
            "{bad}: {report}"
        );
    }
    let mut nan = a.clone();
    nan.outputs[0].parts[0].map[0][2] = f64::NAN;
    let mut report = Report::default();
    report.compare("one", &a, &nan, GATE);
    let known = [Known {
        class: "maps",
        rows: is_map,
        bound: Some(1.0),
    }];
    let held = std::panic::catch_unwind(|| check("nan", &report, &known));
    assert!(held.is_err(), "a NaN row passed its bound");
}

// --- L2: today's expo and a synthetic declared mode. ---

/// One output of 1920x1200 at 1.5 (1280x800 logical); groups 1–4 on a 2×2 grid, group 1
/// shown; `a` and `c` in group 1 (`c` minimized), `b` in group 2, `d` in group 3 (hidden by
/// the policy).
fn world() -> World {
    let window = |name, rect, group, shown| WindowSpec {
        name,
        rect,
        group: Some(group),
        shown,
    };
    World {
        outputs: vec![OutputSpec {
            mode: (1920, 1200),
            scale: 180,
        }],
        groups: (1..=4)
            .map(|id| GroupSpec {
                id,
                cell: Some(((id - 1) % 2, (id - 1) / 2)),
                output: None,
            })
            .collect(),
        windows: vec![
            window("c", (200.0, 150.0, 300.0, 200.0), 1, Visibility::Minimized),
            window("d", (300.0, 300.0, 200.0, 200.0), 3, Visibility::Hidden),
            window("b", (600.0, 200.0, 300.0, 200.0), 2, Visibility::Shown),
            window("a", (100.0, 100.0, 400.0, 300.0), 1, Visibility::Shown),
        ],
        shown: vec![(0, 1)],
        config: None,
    }
}

/// The output's logical area.
fn area() -> Rect<f64, GlobalLogical> {
    Rect::new(
        Point::new(0.0, 0.0),
        Size::new(1280.0, 800.0).expect("a size"),
    )
    .expect("a rect")
}

/// Today's expo's layout of the world's 2×2 grid.
fn layout() -> Layout {
    Layout::new(area(), 2, 2, OFFSET).expect("a layout")
}

/// The middle of the tile of item `i` (row by row), global logical.
fn middle(i: u32) -> (f64, f64) {
    let tile = layout().tile((i % 2, i / 2));
    (
        tile.left() + tile.width() / 2.0,
        tile.top() + tile.height() / 2.0,
    )
}

/// The point of the desktop's `(x, y)` in the tile of item `i`, global logical.
fn in_tile(i: u32, (x, y): (f64, f64)) -> (f64, f64) {
    let tile = layout().tile((i % 2, i / 2));
    let k = tile.width() / 1280.0;
    (tile.left() + x * k, tile.top() + y * k)
}

/// `values[k]` at `x = k` (Lagrange's polynomial; all the same: a constant).
fn per_index(kir: &mut Kir, x: u16, values: &[f64]) -> u16 {
    if values.iter().all(|v| v.to_bits() == values[0].to_bits()) {
        return kir.constant(values[0]);
    }
    let n = values.len();
    let mut sum = kir.constant(0.0);
    for (k, &v) in values.iter().enumerate() {
        let denominator: f64 = (0..n)
            .filter(|&j| j != k)
            .map(|j| k as f64 - j as f64)
            .product();
        let mut term = kir.constant(v / denominator);
        for j in (0..n).filter(|&j| j != k) {
            let at = kir.constant(j as f64);
            let factor = kir.sub(x, at);
            term = kir.mul(term, factor);
        }
        sum = kir.add(sum, term);
    }
    sum
}

/// 1 where `d` is 0, else 0, for the whole numbers `d` of `-(n − 1)..=(n − 1)`.
fn is_zero(kir: &mut Kir, d: u16, n: i64) -> u16 {
    let mut term = kir.constant(1.0);
    for j in (-(n - 1)..n).filter(|&j| j != 0) {
        let at = kir.constant(j as f64);
        let factor = kir.sub(d, at);
        let scaled = kir.constant(1.0 / (-j as f64));
        let factor = kir.mul(factor, scaled);
        term = kir.mul(term, factor);
    }
    term
}

/// How a synthetic expo's tile is lit: at once by CHOICE, or by its driven item value.
#[derive(Copy, Clone)]
enum Light {
    AtOnce,
    Driven,
}

/// A frame program that puts item INDEX's tile where today's expo does at rest, on the
/// world's output (`shift`: physical pixels added to each tile's x, by item), lit 1 when
/// chosen and today's 0.7 otherwise (at once, or as the item's driven value: `light`).
fn expo_frame(shift: [f64; 4], light: Light) -> IrProgram {
    let (w, h, k) = (1920.0, 1200.0, 1.5);
    let tiles: Vec<Rect<f64, GlobalLogical>> =
        (0..4).map(|i| layout().tile((i % 2, i / 2))).collect();
    let mut kir = Kir::new(12, 2);
    let index = kir.input(0);
    // CHOICE, or the driven light.
    let second = kir.input(1);
    let entries: [Vec<f64>; 9] = [
        tiles.iter().map(|t| t.width() / 1280.0 * w).collect(),
        vec![0.0; 4],
        (tiles.iter().zip(shift))
            .map(|(t, s)| t.left() * k + s)
            .collect(),
        vec![0.0; 4],
        tiles.iter().map(|t| t.height() / 800.0 * h).collect(),
        tiles.iter().map(|t| t.top() * k).collect(),
        vec![0.0; 4],
        vec![0.0; 4],
        vec![1.0; 4],
    ];
    let mut regs: Vec<u16> = entries
        .iter()
        .map(|v| per_index(&mut kir, index, v))
        .collect();
    let brightness = match light {
        Light::AtOnce => lit(&mut kir, index, second),
        Light::Driven => second,
    };
    regs.push(brightness);
    regs.push(kir.constant(1.0));
    regs.push(kir.constant(0.0));
    for (slot, reg) in regs.into_iter().enumerate() {
        kir.store(u16::try_from(slot).expect("a slot"), reg);
    }
    let read = match light {
        Light::AtOnce => IrSymbol::Overview(OverviewSymbol::Choice),
        Light::Driven => IrSymbol::OverviewValue(0),
    };
    IrProgram {
        code: kir.bytes(ENTRY),
        inputs: vec![IrSymbol::Overview(OverviewSymbol::Index), read],
    }
}

/// 1 where `index` is `choice`, else today's 0.7 (over the world's 4 items).
fn lit(kir: &mut Kir, index: u16, choice: u16) -> u16 {
    let d = kir.sub(index, choice);
    let chosen = is_zero(kir, d, 4);
    let one = kir.constant(1.0);
    let not = kir.sub(one, chosen);
    let dim = kir.constant(0.7);
    let dimmed = kir.mul(not, dim);
    kir.add(chosen, dimmed)
}

/// An item value whose target is the tile's light by CHOICE, driven over today's 200 ms
/// (`transition_length`; linear: the samples are at rest).
fn light_value() -> OverviewValue {
    let mut kir = Kir::new(1, 2);
    let index = kir.input(0);
    let choice = kir.input(1);
    let light = lit(&mut kir, index, choice);
    kir.store(0, light);
    OverviewValue {
        target: Some(IrProgram {
            code: kir.bytes(TARGET_ENTRY),
            inputs: vec![
                IrSymbol::Overview(OverviewSymbol::Index),
                IrSymbol::Overview(OverviewSymbol::Choice),
            ],
        }),
        animation: Some(UiAnimation::Timed(AnimationSpec {
            effect: Effect::Unspecified,
            duration_ms: 200,
            curve: None,
            params: None,
            user_effect: None,
        })),
        precision: EffectPrecision::Fraction,
    }
}

fn key(spec: &str, action: OverviewAction) -> OverviewInput {
    OverviewInput {
        on: OverviewTrigger::Key(spec.to_owned()),
        action: Some(action),
    }
}

/// A declared mode built here that does what today's expo does at rest: config.toml's `expo`
/// opens it, a tile for each group of the grid, today's background, the keys (arrows, Return,
/// 1–4), hover chooses, a click shows the window under the pointer or the group; it opens and
/// closes at once (`shift` moves tiles: the injected difference).
fn synthetic_expo(shift: [f64; 4]) -> DeclareOverview {
    let mut inputs = vec![
        key("Return", OverviewAction::ShowGroup),
        key("Left", OverviewAction::Direction(SnapEdge::Left)),
        key("Right", OverviewAction::Direction(SnapEdge::Right)),
        key("Up", OverviewAction::Direction(SnapEdge::Top)),
        key("Down", OverviewAction::Direction(SnapEdge::Bottom)),
        OverviewInput {
            on: OverviewTrigger::Click(0),
            action: Some(OverviewAction::ShowUnderPointer),
        },
    ];
    inputs.extend((1..=4).map(|n| key(&format!("{n}"), OverviewAction::Number(n))));
    DeclareOverview {
        id: OverviewModeId(1),
        body: Some(OverviewBody {
            entry: Some(OverviewEntry {
                kind: OverviewOpener::Key("Super+E".into()),
                flags: BindingFlags::default(),
                config_action: Some("expo".into()),
            }),
            source: OverviewSource::GroupGrid,
            closing: OverviewClosing::AfterMotionAndAnswer,
            holds_modifiers: false,
            shows_group_switch: true,
            group_cause: GroupSwitchCause::Expo,
            window_source: ActivationSource::Overview,
            background: 0x1a1a_1aff,
            nodes: vec![OverviewNode {
                view: OverviewView::Group,
                for_each: true,
                transform: 0,
                tint: Some(9),
                panels: false,
                depth: Some(11),
            }],
            frame: Some(expo_frame(shift, Light::AtOnce)),
            inputs,
            drag: None,
            wheel: None,
            open_animation: Some(UiAnimation::None),
            mode_values: Vec::new(),
            item_values: Vec::new(),
            background_from_config: None,
            open_animation_from_config: None,
            pointer_chooses: true,
        }),
        default_package: false,
        revision: 1,
    }
}

fn sample(name: &str, probes: Vec<(f64, f64)>) -> Step {
    Step::Sample {
        name: name.to_owned(),
        probes,
    }
}

/// Opens with Super+E (the pointer on the output), compares at rest, steps right, hovers the
/// fourth tile, clicks `a` in its tile and the policy refuses (the sample after tells what was
/// asked), opens again, steps right and (at rest) Return shows group 2, which the policy
/// allows. Each sample is at rest or at the instant of a choice, where today's expo has not
/// moved yet (the synthetic mode has no motion: its lights change at once).
fn script() -> Vec<Step> {
    let probes = vec![
        middle(0),
        middle(1),
        middle(3),
        in_tile(0, (300.0, 250.0)),
        (5.0, 5.0),
    ];
    let super_e = [
        Step::Key(KEY_LEFTMETA, true),
        Step::Key(KEY_E, true),
        Step::Key(KEY_E, false),
        Step::Key(KEY_LEFTMETA, false),
    ];
    let press = |code| [Step::Key(code, true), Step::Key(code, false)];
    let mut steps = vec![Step::Pointer(640.0, 400.0)];
    steps.extend(super_e.clone());
    steps.extend([Step::At(400), sample("opened", probes.clone())]);
    steps.extend(press(KEY_RIGHT));
    steps.extend([Step::At(700), sample("right", probes.clone())]);
    let (x, y) = middle(3);
    steps.extend([
        Step::Pointer(x, y),
        Step::At(1000),
        sample("hover", probes.clone()),
        // Neither takes the wheel.
        Step::Wheel {
            value: 15.0,
            v120: 120,
        },
    ]);
    let (x, y) = in_tile(0, (300.0, 250.0));
    steps.extend([
        Step::Pointer(x, y),
        Step::Button(BTN_LEFT, true),
        Step::Button(BTN_LEFT, false),
        Step::Answer(false),
        Step::At(1500),
        sample("refused", Vec::new()),
        Step::Pointer(640.0, 400.0),
    ]);
    steps.extend(super_e);
    steps.extend([Step::At(2000), sample("again", probes)]);
    steps.extend(press(KEY_RIGHT));
    steps.push(Step::At(2300));
    steps.extend(press(KEY_ENTER));
    steps.extend([
        sample("chosen", Vec::new()),
        Step::Answer(true),
        Step::At(2800),
        sample("shown", Vec::new()),
    ]);
    steps
}

/// Today's expo and the synthetic mode draw, hit and ask the same at rest: the thumbnails of
/// the shown windows of each group where today's tiles are (none of `c`, minimized, nor `d`,
/// hidden), lit by the choice, on today's background; hover and clicks answer the same; the
/// policy is asked the same, and a refusal and a choice end both.
#[test]
fn today_s_expo_and_an_equivalent_declared_mode_are_the_same_at_rest() {
    let report = run(&world(), &script(), vec![synthetic_expo([0.0; 4])], GATE);
    assert_eq!(report.samples, 7);
    assert!(report.passes(), "{report}");
}

/// The synthetic mode lit by a driven item value (200 ms to the choice, as the default
/// package's expo), sampled 300 ms after the input that moved the choice: the same as today's
/// expo, whose selection moves from the input's time. A side draws a frame after each input
/// (as the product's redraw), so a driven value sees its new target at the input's time and
/// not at the next `At` (which would make it lag by the script's step, a difference of the
/// tool's and not of the modes').
#[test]
fn a_driven_value_moves_from_the_input_s_time() {
    let mut driven = synthetic_expo([0.0; 4]);
    let body = driven.body.as_mut().expect("a body");
    body.frame = Some(expo_frame([0.0; 4], Light::Driven));
    body.item_values = vec![light_value()];
    let report = run(&world(), &script(), vec![driven], GATE);
    assert_eq!(report.samples, 7);
    assert!(report.passes(), "{report}");
}

/// A declared mode kokeWM does not take (here: no frame program) leaves the declared side's
/// keys to today's Rust mode: the run does not pass as if the two were the same, and its row
/// tells that the declared side showed today's mode.
#[test]
fn a_declared_side_that_shows_today_s_mode_fails() {
    let mut refused = synthetic_expo([0.0; 4]);
    refused.body.as_mut().expect("a body").frame = None;
    let report = run(&world(), &script(), vec![refused], GATE);
    assert!(!report.passes(), "{report}");
    let rows = report.rows_of("opened", "path");
    assert_eq!(rows.len(), 1, "{report}");
    assert_eq!(
        (rows[0].rust.as_str(), rows[0].declared.as_str()),
        ("today's", "today's")
    );
}

/// The synthetic mode with tile 2 (group 2's, which shows `b`) moved by a physical pixel: the
/// run fails, and its rows tell the step, `b`'s thumbnail and its map's x by +1.
#[test]
fn an_injected_difference_fails_with_its_row() {
    let report = run(
        &world(),
        &script(),
        vec![synthetic_expo([0.0, 1.0, 0.0, 0.0])],
        GATE,
    );
    assert!(!report.passes());
    let rows = report.rows_of("opened", "map[0][2]");
    assert_eq!(rows.len(), 1, "{report}");
    assert_eq!(rows[0].node, "o0 thumbnail b #0");
    assert!(
        (rows[0].delta.expect("a number") - 1.0).abs() < 1e-9,
        "{report}"
    );
    assert!(
        (report.rows.iter()).all(|r| r.node == "o0 thumbnail b #0" && r.field == "map[0][2]"),
        "only b's map: {report}"
    );
}
