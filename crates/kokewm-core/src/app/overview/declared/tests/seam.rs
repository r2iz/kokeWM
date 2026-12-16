// SPDX-License-Identifier: GPL-3.0-or-later
//! The seam with the contract (O1's integration): koke-policy's checks and these are one on
//! the caps and the symbols, and the SDK's programs (koke-ir's golden of O1's sample: the
//! translator's frame programs and the SDK's value targets) take their places in a declared
//! mode and run to the C# outputs, bit for bit. JOIN maps the contract onto [`ModeParts`].

use koke_ir::Solver;
use koke_policy::contract::OverviewSymbol as Wire;
use koke_policy::{limits, overview};
use koke_ui::Animation;
use koke_ui::animate::Precision;

use super::super::check::{
    Checked, DeclaredMode, ITEM_VALUES, MAX_INPUTS, MAX_ITEMS, MAX_TEMPLATES, MODE_VALUES,
    PROGRAM_COST, TOTAL_COST,
};
use super::super::mode::{
    Input, ModeParts, ProgramParts, Source, Symbol, Template, ValueParts, View,
};
use super::parts;

const GOLDEN: &str = include_str!("../../../../../../koke-ir/testdata/overview-sdk.txt");

/// The freeze table 1.4's symbols in order (1..=16): the golden's names, both sides' values.
const SYMBOLS: [(&str, Wire, Symbol); 16] = [
    ("open", Wire::Open, Symbol::Open),
    ("index", Wire::Index, Symbol::Index),
    ("count", Wire::Count, Symbol::Count),
    ("choice", Wire::Choice, Symbol::Choice),
    ("choice_motion", Wire::ChoiceMotion, Symbol::ChoiceMotion),
    ("drag_x", Wire::DragX, Symbol::DragX),
    ("drag_y", Wire::DragY, Symbol::DragY),
    ("wheel", Wire::Wheel, Symbol::Wheel),
    ("output_width", Wire::OutputWidth, Symbol::OutputWidth),
    ("output_height", Wire::OutputHeight, Symbol::OutputHeight),
    ("item_left", Wire::ItemLeft, Symbol::ItemLeft),
    ("item_top", Wire::ItemTop, Symbol::ItemTop),
    ("item_right", Wire::ItemRight, Symbol::ItemRight),
    ("item_bottom", Wire::ItemBottom, Symbol::ItemBottom),
    ("rows", Wire::Rows, Symbol::Rows),
    ("columns", Wire::Columns, Symbol::Columns),
];

#[test]
fn the_caps_and_symbols_are_one_on_both_sides() {
    assert_eq!(limits::MAX_OVERVIEW_COST, PROGRAM_COST);
    assert_eq!(u64::from(limits::MAX_OVERVIEW_TOTAL_COST), TOTAL_COST);
    assert_eq!(limits::MAX_OVERVIEW_INPUTS, MAX_INPUTS);
    assert_eq!(limits::MAX_PROGRAM_INPUTS, MAX_INPUTS);
    assert_eq!(overview::MAX_TEMPLATES, MAX_TEMPLATES);
    assert_eq!(overview::MAX_ITEMS, MAX_ITEMS);
    assert_eq!(overview::MAX_MODE_VALUES, MODE_VALUES);
    assert_eq!(overview::MAX_ITEM_VALUES, ITEM_VALUES);
    for (name, wire, symbol) in SYMBOLS {
        assert_eq!(format!("{wire:?}"), format!("{symbol:?}"), "{name}");
    }
}

struct Golden {
    name: String,
    code: Vec<u8>,
    inputs: Vec<Input>,
    runs: Vec<(Vec<f64>, Vec<f64>)>,
}

fn input(name: &str) -> Input {
    if let Some(place) = name.strip_prefix("value:") {
        return Input::Value(place.parse().expect("a place"));
    }
    if let Some(path) = name.strip_prefix("config:") {
        return Input::Config(path.to_owned());
    }
    let (_, _, symbol) = SYMBOLS
        .iter()
        .find(|(n, _, _)| *n == name)
        .unwrap_or_else(|| panic!("no symbol {name}"));
    Input::Symbol(*symbol)
}

fn number(text: &str) -> f64 {
    match text {
        "nan" => f64::NAN,
        "inf" => f64::INFINITY,
        "-inf" => f64::NEG_INFINITY,
        _ => text.parse().unwrap_or_else(|_| panic!("no number: {text}")),
    }
}

/// The golden's programs in order, with their runs.
fn golden() -> Vec<Golden> {
    let mut programs: Vec<Golden> = Vec::new();
    let mut run = None;
    for line in GOLDEN
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let words: Vec<&str> = line.split(' ').collect();
        if words[0] == "program" {
            programs.push(Golden {
                name: words[1].to_owned(),
                code: (0..words[3].len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&words[3][i..i + 2], 16).expect("hex"))
                    .collect(),
                inputs: Vec::new(),
                runs: Vec::new(),
            });
            continue;
        }
        let last = programs.last_mut().expect("a program first");
        match words[0] {
            "inputs" => last.inputs = words[2..].iter().map(|w| input(w)).collect(),
            "outputs" => {}
            "run" => run = Some(words[2..].iter().map(|w| number(w)).collect()),
            "expect" => last.runs.push((
                run.take().expect("a run before"),
                words[1..].iter().map(|w| number(w)).collect(),
            )),
            other => panic!("no line {other}"),
        }
    }
    programs
}

fn program(golden: &Golden) -> ProgramParts {
    ProgramParts {
        code: golden.code.clone(),
        inputs: golden.inputs.clone(),
    }
}

/// Each sample mode of the golden: its frame program, its driven values' targets as the mode's
/// values (in place order: the frame's `value:N` reads them), one free template.
fn modes() -> Vec<(String, ModeParts, Vec<Golden>)> {
    let mut modes: Vec<(String, ModeParts, Vec<Golden>)> = Vec::new();
    for g in golden() {
        let (mode, part) = g.name.split_once('.').expect("mode.part");
        if part == "frame" {
            let template = Template {
                view: View::Group,
                for_each: true,
                transform: 0,
                tint: None,
                depth: None,
                panels: false,
            };
            let parts = parts(Source::GroupGrid, vec![template], program(&g));
            modes.push((mode.to_owned(), parts, vec![g]));
        } else {
            let (name, parts, programs) = modes.last_mut().expect("a frame first");
            assert_eq!(name, mode, "{} after its frame", g.name);
            parts.mode_values.push(ValueParts {
                target: program(&g),
                animation: Animation::None,
                precision: Precision::Fraction,
            });
            programs.push(g);
        }
    }
    modes
}

fn runs_bit_for_bit(solver: &mut Solver, checked: &Checked, golden: &Golden) {
    for (n, (inputs, want)) in golden.runs.iter().enumerate() {
        let mut out = vec![f64::NAN; want.len()];
        solver
            .run(&checked.program, checked.entry, &mut out, inputs)
            .unwrap_or_else(|f| panic!("{} #{n}: {f:?}", golden.name));
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&out), bits(want), "{} #{n}", golden.name);
    }
}

#[test]
fn the_sdk_s_programs_take_their_places_and_run_to_the_csharp_outputs() {
    let mut solver = Solver::default();
    let mut programs = 0;
    for (name, parts, golden) in modes() {
        let mode = DeclaredMode::check(1, 1, parts)
            .unwrap_or_else(|e| panic!("the sample's {name} mode: {e}"));
        runs_bit_for_bit(&mut solver, &mode.frame, &golden[0]);
        for (value, golden) in mode.mode_values.iter().zip(&golden[1..]) {
            runs_bit_for_bit(&mut solver, &value.target, golden);
        }
        programs += golden.len();
    }
    assert_eq!(programs, 7);
}
