// SPDX-License-Identifier: GPL-3.0-or-later
//! The translator's KIR1 (m7-plan 4.3, S2): the programs Koke.Policy.Translate and the SDK make
//! of a wobbly-like 4×4 simulation (`testdata/simulation-sdk.txt`, which Koke.Policy.Tests'
//! `SimulationGoldenTests` writes) are read and checked by koke-ir against an interface built
//! here from the freeze table 1.3 (`SimulationBody`: f64 slots then i32, at most 1024; the
//! `SimulationSymbol` and config inputs; init, step, grab and release required, the others
//! optional; step at most 4,096 units and the event entries 8,192), and solved through P0-1's
//! scenario to the C# entries' states, bit for bit (the sample's hypot is the SDK's
//! `SimulationMath.Hypot`, this crate's algorithm in C#).
//! The production simulation interface is S3's.

use std::collections::HashMap;

use koke_ir::{EntrySpec, Input, Interface, Phase, Program, Slot, Solver, Stores, Ty};

/// The freeze table 1.3's `SimulationSymbol`s, in order (1..=12).
const SYMBOLS: [&str; 12] = [
    "rest_left",
    "rest_top",
    "rest_right",
    "rest_bottom",
    "anchor_x",
    "anchor_y",
    "pointer_x",
    "pointer_y",
    "pointer_velocity_x",
    "pointer_velocity_y",
    "dt",
    "scale",
];

/// The entries of the freeze table 1.3 and whether a simulation must have them.
const ENTRIES: [(&str, bool); 8] = [
    ("init", true),
    ("step", true),
    ("grab", true),
    ("release", true),
    ("drag", false),
    ("resize", false),
    ("scale", false),
    ("jump", false),
];

const MAX_SLOTS: usize = 1024;
const STEP_COST: u32 = 4096;
const EVENT_COST: u32 = 8192;

struct Golden {
    slots: Vec<(Ty, String)>,
    programs: Vec<(String, Vec<u8>, Vec<String>)>,
    config: HashMap<String, f64>,
    runs: Vec<(String, Vec<f64>, Vec<f64>)>,
}

fn number(text: &str) -> f64 {
    match text {
        "nan" => f64::NAN,
        "inf" => f64::INFINITY,
        "-inf" => f64::NEG_INFINITY,
        _ => text.parse().unwrap_or_else(|_| panic!("no number: {text}")),
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

fn golden() -> Golden {
    golden_of(include_str!("../testdata/simulation-sdk.txt"))
}

fn golden_of(text: &str) -> Golden {
    let mut golden = Golden {
        slots: Vec::new(),
        programs: Vec::new(),
        config: HashMap::new(),
        runs: Vec::new(),
    };
    let mut pending: Option<(String, Vec<f64>)> = None;
    for line in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "slot" => {
                let ty = match words[1] {
                    "f64" => Ty::F64,
                    "i32" => Ty::I32,
                    other => panic!("slot type {other}"),
                };
                golden.slots.push((ty, words[2].to_owned()));
            }
            "program" => golden
                .programs
                .push((words[1].to_owned(), hex(words[2]), Vec::new())),
            "inputs" => {
                let program = golden
                    .programs
                    .iter_mut()
                    .find(|p| p.0 == words[1])
                    .expect("inputs of a program");
                program.2 = words[2..].iter().map(|w| (*w).to_owned()).collect();
            }
            "config" => {
                golden.config.insert(words[1].to_owned(), number(words[2]));
            }
            "run" => {
                assert!(pending.is_none(), "a run without its state: {line}");
                let symbols: Vec<f64> = words[2..].iter().copied().map(number).collect();
                assert_eq!(
                    symbols.len(),
                    SYMBOLS.len(),
                    "{} #{}: the run's symbols",
                    words[1],
                    golden.runs.len()
                );
                pending = Some((words[1].to_owned(), symbols));
            }
            "state" => {
                let (entry, symbols) = pending.take().expect("a state after a run");
                let state: Vec<f64> = words[1..].iter().copied().map(number).collect();
                assert_eq!(
                    state.len(),
                    golden.slots.len(),
                    "{entry} #{}: the state's slots",
                    golden.runs.len()
                );
                golden.runs.push((entry, symbols, state));
            }
            other => panic!("no line {other}"),
        }
    }
    assert!(pending.is_none(), "a run without its state at the end");
    golden
}

/// An input name of the freeze table 1.3: a `SimulationSymbol` or a config path.
fn input(name: &str) -> Input {
    assert!(
        SYMBOLS.contains(&name) || name.strip_prefix("config:").is_some_and(|p| !p.is_empty()),
        "{name} is no simulation input"
    );
    Input::frame(name)
}

/// The interface of one entry's program: the state's slots, its inputs, and the entry.
fn interface(golden: &Golden, entry: &str, inputs: &[String]) -> Interface {
    let required = ENTRIES
        .iter()
        .find(|(name, _)| *name == entry)
        .unwrap_or_else(|| panic!("{entry} is no simulation entry"))
        .1;
    let cap = if entry == "step" {
        STEP_COST
    } else {
        EVENT_COST
    };
    let spec = EntrySpec::new(entry, Phase::Frame, Stores::AnySlot, cap);
    let slots = golden
        .slots
        .iter()
        .map(|(ty, name)| Slot::new(name, *ty))
        .collect();
    Interface::new(
        inputs.iter().map(|i| input(i)).collect(),
        slots,
        vec![if required { spec } else { spec.optional() }],
    )
    .expect("the interface")
}

fn checked(golden: &Golden) -> HashMap<String, (Program, Vec<String>)> {
    golden
        .programs
        .iter()
        .map(|(entry, code, inputs)| {
            let program = Program::check(code, &interface(golden, entry, inputs))
                .unwrap_or_else(|e| panic!("{entry}: {e}"));
            (entry.clone(), (program, inputs.clone()))
        })
        .collect()
}

/// A state of two f64 slots, then `rows`.
fn two_slots(rows: &str) -> String {
    format!("slot f64 a\nslot f64 b\n{rows}")
}

/// A run of `entry` with every symbol 1.
fn run(entry: &str) -> String {
    format!("run {entry}{}\n", " 1".repeat(SYMBOLS.len()))
}

#[test]
fn a_run_with_its_state_is_read() {
    let golden = golden_of(&two_slots(&format!("{}state 1 2\n", run("init"))));
    assert_eq!(
        golden.runs,
        [("init".to_owned(), vec![1.0; SYMBOLS.len()], vec![1.0, 2.0])]
    );
}

#[test]
#[should_panic(expected = "init #0: the state's slots")]
fn a_short_state_is_refused() {
    golden_of(&two_slots(&format!("{}state 1\n", run("init"))));
}

#[test]
#[should_panic(expected = "init #0: the state's slots")]
fn an_empty_state_is_refused() {
    golden_of(&two_slots(&format!("{}state\n", run("init"))));
}

#[test]
#[should_panic(expected = "init #0: the run's symbols")]
fn a_run_without_every_symbol_is_refused() {
    golden_of(&two_slots("run init 1 2\nstate 1 2\n"));
}

#[test]
#[should_panic(expected = "a run without its state")]
fn a_missing_final_state_is_refused() {
    golden_of(&two_slots(&format!(
        "{}state 1 2\n{}",
        run("init"),
        run("step")
    )));
}

#[test]
#[should_panic(expected = "a run without its state")]
fn a_run_followed_by_a_run_is_refused() {
    golden_of(&two_slots(&format!(
        "{}{}state 1 2\n",
        run("init"),
        run("step")
    )));
}

#[test]
fn the_state_is_f64_slots_then_i32_ones_within_the_cap() {
    let golden = golden();
    assert!(golden.slots.len() <= MAX_SLOTS);
    let f64s = golden.slots.iter().take_while(|s| s.0 == Ty::F64).count();
    assert!(golden.slots[f64s..].iter().all(|s| s.0 == Ty::I32));
    assert_eq!((f64s, golden.slots.len() - f64s), (64, 2));
}

#[test]
fn every_entry_is_checked_against_the_freeze_tables_interface() {
    let golden = golden();
    let programs = checked(&golden);
    let mut names: Vec<&str> = programs.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["drag", "grab", "init", "release", "step"]);
    for (entry, required) in ENTRIES {
        assert!(
            !required || programs.contains_key(entry),
            "{entry} is required"
        );
    }
    let (step, _) = &programs["step"];
    let cost = step.cost(step.entry("step").expect("step"));
    assert!(
        cost > 0 && cost <= u64::from(STEP_COST),
        "step costs {cost}"
    );
}

#[test]
fn the_solver_gives_the_csharp_states_bit_for_bit() {
    let golden = golden();
    let programs = checked(&golden);
    let mut state = vec![0.0; golden.slots.len()];
    let mut solver = Solver::default();
    for (n, (entry, symbols, want)) in golden.runs.iter().enumerate() {
        assert_eq!(want.len(), golden.slots.len(), "{entry} #{n}");
        let (program, inputs) = &programs[entry];
        let values: Vec<f64> = inputs
            .iter()
            .map(|name| match name.strip_prefix("config:") {
                Some(path) => golden.config[path],
                None => symbols[SYMBOLS.iter().position(|s| s == name).expect("a symbol")],
            })
            .collect();
        let at = program.entry(entry).expect("the entry");
        solver
            .run(program, at, &mut state, &values)
            .unwrap_or_else(|f| panic!("{entry} #{n}: {f:?}"));
        for (i, (got, want)) in state.iter().zip(want).enumerate() {
            assert_eq!(
                got.to_bits(),
                want.to_bits(),
                "{entry} #{n}: slot {} is {got:e} in KIR1, {want:e} in C#",
                golden.slots[i].1
            );
        }
    }
    assert!(golden.runs.len() > 150, "{} runs", golden.runs.len());
}
