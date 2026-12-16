// SPDX-License-Identifier: GPL-3.0-or-later
//! The reader of `testdata/effects-sdk-grid.txt` (the E0/E1 join, m7-plan 4.3): the SDK's sample
//! effects as its `IrBuilder` encodes them, and the C# reference evaluation of their Build methods
//! on a grid of inputs. The file's head says its form; Koke.Policy.Tests' `EffectGridTests`
//! writes it (`KOKE_REGEN=1`). koke-ir's `tests/effects_sdk.rs` solves it against the C#
//! values, and kokewm-core's fx join test (`fx/look/ir_join.rs`, which includes this file)
//! against kokeWM's own look. `testdata/effects-default-grid.txt` (the default package's six
//! effects, J-6301; `DefaultEffectGridTests` writes it) has the same form
//! (`tests/effects_default.rs`).
#![allow(dead_code)]

use std::collections::BTreeMap;

use koke_ir::{EntrySpec, Input, Interface, Phase, Program, Slot, Solver, Stores, Ty};

/// The file, from the repository.
pub const FILE: &str = include_str!("../../testdata/effects-sdk-grid.txt");
/// The default package's file.
pub const DEFAULT_FILE: &str = include_str!("../../testdata/effects-default-grid.txt");

/// The cost cap of an effect's program (koke-policy's `MAX_EFFECT_COST`).
pub const EFFECT_COST: u32 = 4096;

/// One case of one effect: its two programs, what they read, and its grid.
#[derive(Debug, Clone, Default)]
pub struct GridCase {
    pub effect: String,
    pub mask: u32,
    pub start: Vec<u8>,
    pub start_inputs: Vec<String>,
    pub frame: Vec<u8>,
    pub frame_inputs: Vec<String>,
    pub costs: (u64, u64),
    /// Each driven value's channel and the start slots of its from and to.
    pub values: Vec<(String, usize, usize)>,
    /// The start slots below this are the driven values' places (J-5650: they come first).
    pub driven_places: usize,
    pub outputs: Vec<String>,
    pub scenarios: Vec<Scenario>,
}

/// The start symbols' values, the C# reference's ends of the driven values, and its frames.
#[derive(Debug, Clone, Default)]
pub struct Scenario {
    pub symbols: BTreeMap<String, f64>,
    /// Each value's from and to, in order.
    pub ends: Vec<f64>,
    /// The driven values (in order) and the frame's outputs.
    pub points: Vec<(Vec<f64>, Vec<f64>)>,
}

/// A value as the file writes it (`nan`, `inf`, `-inf`, `-0` or a decimal).
pub fn number(text: &str) -> f64 {
    text.parse()
        .unwrap_or_else(|_| panic!("not a number: {text}"))
}

fn hex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "odd hex");
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

fn numbers(words: &[&str]) -> Vec<f64> {
    words.iter().map(|w| number(w)).collect()
}

/// Every case of the file, in its order.
pub fn cases() -> Vec<GridCase> {
    cases_in(FILE)
}

/// Every case of `file` (a grid file's text), in its order.
pub fn cases_in(file: &str) -> Vec<GridCase> {
    let mut cases: Vec<GridCase> = Vec::new();
    let mut effect = String::new();
    for (n, raw) in file.lines().enumerate() {
        let line = raw.split('#').next().unwrap().trim();
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&key, rest)) = words.split_first() else {
            continue;
        };
        let at = || format!("line {}: {raw}", n + 1);
        if key == "effect" {
            effect = rest[0].to_owned();
            continue;
        }
        if key == "case" {
            cases.push(GridCase {
                effect: effect.clone(),
                mask: rest[0].parse().unwrap_or_else(|_| panic!("{}", at())),
                ..GridCase::default()
            });
            continue;
        }
        let case = cases.last_mut().unwrap_or_else(|| panic!("{}", at()));
        match key {
            "start" => case.start = hex(rest[0]),
            "start-inputs" => case.start_inputs = rest.iter().map(|s| s.to_string()).collect(),
            "frame" => case.frame = hex(rest[0]),
            "frame-inputs" => case.frame_inputs = rest.iter().map(|s| s.to_string()).collect(),
            "cost" => case.costs = (rest[0].parse().unwrap(), rest[1].parse().unwrap()),
            "value" => case.values.push((
                rest[0].to_owned(),
                rest[1].parse().unwrap(),
                rest[2].parse().unwrap(),
            )),
            "driven-places" => case.driven_places = rest[0].parse().unwrap(),
            "outputs" => case.outputs = rest.iter().map(|s| s.to_string()).collect(),
            "scenario" => case.scenarios.push(Scenario {
                symbols: rest
                    .iter()
                    .map(|pair| {
                        let (name, value) =
                            pair.split_once('=').unwrap_or_else(|| panic!("{}", at()));
                        (name.to_owned(), number(value))
                    })
                    .collect(),
                ..Scenario::default()
            }),
            "ends" => case.scenarios.last_mut().expect("a scenario").ends = numbers(rest),
            "point" => {
                let split = rest
                    .iter()
                    .position(|w| *w == "=")
                    .unwrap_or_else(|| panic!("{}", at()));
                case.scenarios
                    .last_mut()
                    .expect("a scenario")
                    .points
                    .push((numbers(&rest[..split]), numbers(&rest[split + 1..])));
            }
            _ => panic!("{}", at()),
        }
    }
    cases
}

/// The checked programs of a case and how to run them.
pub struct Solved {
    pub start: Program,
    pub frame: Program,
}

fn slots(count: usize, prefix: &str) -> Vec<Slot> {
    (0..count)
        .map(|i| Slot::new(&format!("{prefix}{i}"), Ty::F64))
        .collect()
}

impl GridCase {
    /// The name of the case, for messages.
    pub fn name(&self) -> String {
        format!("{} case {}", self.effect, self.mask)
    }

    /// Both programs checked by koke-ir as an effect's are (the start's slots its outputs,
    /// every slot stored once, each within the effect cap): the start's watched on the driven
    /// values' places only (CX2-1: a start value the frame reads may be one its look leaves
    /// untaken, not finite, and the frame's output is where a value is watched), the frame's
    /// stored values carried as they come (the grid compares them, NaN too).
    pub fn check(&self) -> Solved {
        let start_slots = u16::from_le_bytes([self.start[4], self.start[5]]) as usize;
        let start = Interface::new(
            self.start_inputs.iter().map(|s| Input::start(s)).collect(),
            slots(start_slots, "start output "),
            vec![
                EntrySpec::new("start", Phase::Start, Stores::EverySlot, EFFECT_COST)
                    .watch_slots(0..self.driven_places),
            ],
        )
        .expect("the start interface");
        let frame = Interface::new(
            self.frame_inputs.iter().map(|s| Input::frame(s)).collect(),
            slots(self.outputs.len(), "output "),
            vec![
                EntrySpec::new("frame", Phase::Frame, Stores::EverySlot, EFFECT_COST)
                    .without_finite_watch(),
            ],
        )
        .expect("the frame interface");
        Solved {
            start: Program::check(&self.start, &start)
                .unwrap_or_else(|e| panic!("{} start: {e}", self.name())),
            frame: Program::check(&self.frame, &frame)
                .unwrap_or_else(|e| panic!("{} frame: {e}", self.name())),
        }
    }
}

impl Solved {
    /// The start program's outputs for `scenario`.
    pub fn start(&self, case: &GridCase, scenario: &Scenario) -> Vec<f64> {
        let inputs: Vec<f64> = case
            .start_inputs
            .iter()
            .map(|input| {
                let symbol = input.strip_prefix("start:").expect("a start symbol");
                *scenario
                    .symbols
                    .get(symbol)
                    .unwrap_or_else(|| panic!("{}: no {symbol}", case.name()))
            })
            .collect();
        let mut out = self.start.new_state();
        let entry = self.start.entry("start").expect("start");
        Solver::default()
            .run(&self.start, entry, &mut out, &inputs)
            .unwrap_or_else(|e| panic!("{} start: {e}", case.name()));
        out
    }

    /// The frame program's outputs for the driven values `driven` after the start gave `started`.
    pub fn frame(&self, case: &GridCase, started: &[f64], driven: &[f64]) -> Vec<f64> {
        let inputs: Vec<f64> = case
            .frame_inputs
            .iter()
            .map(|input| match input.split_once(':') {
                Some(("driven", i)) => driven[i.parse::<usize>().expect("an index")],
                Some(("start-output", i)) => started[i.parse::<usize>().expect("an index")],
                _ => panic!("{}: no grid value for {input}", case.name()),
            })
            .collect();
        let mut out = self.frame.new_state();
        let entry = self.frame.entry("frame").expect("frame");
        Solver::default()
            .run(&self.frame, entry, &mut out, &inputs)
            .unwrap_or_else(|e| panic!("{} frame: {e}", case.name()));
        out
    }
}

/// Whether `a` and `b` are the same value: equal bits, or both NaN.
pub fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// Each case's programs are checked and weigh what the SDK says.
pub fn check_costs(cases: &[GridCase]) {
    for case in cases {
        let solved = case.check();
        let start = solved.start.entry("start").expect("start");
        let frame = solved.frame.entry("frame").expect("frame");
        assert_eq!(
            (solved.start.cost(start), solved.frame.cost(frame)),
            case.costs,
            "{}: koke-ir's cost and the SDK's",
            case.name()
        );
    }
}

/// Solves each case on its grid against the C# reference, bit for bit: how many values it
/// compared.
pub fn compare_with_reference(cases: &[GridCase]) -> usize {
    let mut compared = 0usize;
    for case in cases {
        let solved = case.check();
        assert!(!case.scenarios.is_empty(), "{}", case.name());
        for (s, scenario) in case.scenarios.iter().enumerate() {
            let started = solved.start(case, scenario);
            for (v, (channel, from, to)) in case.values.iter().enumerate() {
                for (end, place) in [(0, from), (1, to)] {
                    let (got, want) = (started[*place], scenario.ends[2 * v + end]);
                    assert!(
                        same(got, want),
                        "{} scenario {s}: {channel}'s end {end}: KIR1 {got:e}, C# {want:e}",
                        case.name()
                    );
                    compared += 1;
                }
            }
            assert!(!scenario.points.is_empty(), "{} scenario {s}", case.name());
            for (driven, want) in &scenario.points {
                let got = solved.frame(case, &started, driven);
                assert_eq!(got.len(), want.len(), "{}", case.name());
                for (i, (g, w)) in got.iter().zip(want).enumerate() {
                    assert!(
                        same(*g, *w),
                        "{} scenario {s} driven {driven:?}: {} KIR1 {g:e}, C# {w:e}",
                        case.name(),
                        case.outputs[i]
                    );
                    compared += 1;
                }
            }
        }
    }
    compared
}
