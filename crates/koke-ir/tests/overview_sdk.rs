// SPDX-License-Identifier: GPL-3.0-or-later
//! The translator's KIR1 of overview frame programs (m7-plan 4.3, 4.6; O1): the four frame
//! programs of O1's overview sample and its driven values' targets
//! (`testdata/overview-sdk.txt`, which Koke.Policy.Tests' `OverviewFixtureTests` writes) are read
//! and checked by koke-ir against an interface built here from the freeze table 1.4 (a frame:
//! one entry `frame` that stores every output once and loads none, f64 outputs, the
//! `OverviewSymbol`, `overview_value` and config inputs, 8,192 units; a target: one entry
//! `target` of one output, `OverviewSymbol` and config inputs, 8,192 units) and solved to the C#
//! reference outputs, bit for bit. A frame program's depth may be NaN or infinite (the freeze
//! table 1.4: the node is not drawn that frame), so its stores are not watched; a target's are.
//! The production interface is kokeWM's (O1's SCENE). The default package's four modes (O4,
//! `testdata/overview-default.txt`, which Koke.Policy.Tests' `DefaultOverviewFixtureTests`
//! writes) are checked and solved the same way.

use koke_ir::{EntrySpec, Input, Interface, Phase, Program, Slot, Solver, Stores, Ty};

/// The freeze table 1.4's `OverviewSymbol`s, in order (1..=16).
const SYMBOLS: [&str; 16] = [
    "open",
    "index",
    "count",
    "choice",
    "choice_motion",
    "drag_x",
    "drag_y",
    "wheel",
    "output_width",
    "output_height",
    "item_left",
    "item_top",
    "item_right",
    "item_bottom",
    "rows",
    "columns",
];

/// The cost cap of a frame program and of a target (`DeclarationLimits.overview_cost`).
const OVERVIEW_COST: u32 = 8192;

struct Golden {
    name: String,
    entry: String,
    code: Vec<u8>,
    inputs: Vec<String>,
    outputs: Vec<String>,
    runs: Vec<(Vec<f64>, Vec<f64>)>,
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

fn golden() -> Vec<Golden> {
    golden_of(include_str!("../testdata/overview-sdk.txt"))
}

/// The default package's overview modes' golden (O4: `testdata/overview-default.txt`, which
/// Koke.Policy.Tests' `DefaultOverviewFixtureTests` writes), in the same format.
fn default_golden() -> Vec<Golden> {
    golden_of(include_str!("../testdata/overview-default.txt"))
}

fn golden_of(text: &str) -> Vec<Golden> {
    let mut programs: Vec<Golden> = Vec::new();
    let mut pending: Option<Vec<f64>> = None;
    for line in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let words: Vec<&str> = line.split(' ').collect();
        let named = |programs: &mut Vec<Golden>| -> usize {
            programs
                .iter()
                .position(|p| p.name == words[1])
                .unwrap_or_else(|| panic!("no program {}", words[1]))
        };
        match words[0] {
            "program" => programs.push(Golden {
                name: words[1].to_owned(),
                entry: words[2].to_owned(),
                code: hex(words[3]),
                inputs: Vec::new(),
                outputs: Vec::new(),
                runs: Vec::new(),
            }),
            "inputs" => {
                let at = named(&mut programs);
                programs[at].inputs = words[2..].iter().map(|w| (*w).to_owned()).collect();
            }
            "outputs" => {
                let at = named(&mut programs);
                programs[at].outputs = words[2..].iter().map(|w| (*w).to_owned()).collect();
            }
            "run" => {
                assert!(pending.is_none(), "a run without its expect: {line}");
                let program = programs.last().expect("a program");
                assert_eq!(program.name, words[1], "a run of the last program");
                let inputs: Vec<f64> = words[2..].iter().copied().map(number).collect();
                assert_eq!(
                    inputs.len(),
                    program.inputs.len(),
                    "{} #{}: the run's inputs",
                    program.name,
                    program.runs.len()
                );
                pending = Some(inputs);
            }
            "expect" => {
                let inputs = pending.take().expect("expected outputs after a run");
                let program = programs.last_mut().expect("a program");
                let want: Vec<f64> = words[1..].iter().copied().map(number).collect();
                assert_eq!(
                    want.len(),
                    program.outputs.len(),
                    "{} #{}: the expected outputs",
                    program.name,
                    program.runs.len()
                );
                program.runs.push((inputs, want));
            }
            other => panic!("no line {other}"),
        }
    }
    assert!(pending.is_none(), "a run without its expect at the end");
    programs
}

/// An input name of the freeze table 1.4: an `OverviewSymbol`, a driven value (frames only) or
/// a config path.
fn input(name: &str, entry: &str) -> Input {
    let value = name
        .strip_prefix("value:")
        .is_some_and(|n| n.parse::<u32>().is_ok());
    assert!(
        SYMBOLS.contains(&name)
            || (value && entry == "frame")
            || name.strip_prefix("config:").is_some_and(|p| !p.is_empty()),
        "{name} is no input of an overview {entry} program"
    );
    Input::frame(name)
}

fn interface(program: &Golden) -> Interface {
    let spec = EntrySpec::new(
        &program.entry,
        Phase::Frame,
        Stores::EverySlot,
        OVERVIEW_COST,
    );
    let spec = match program.entry.as_str() {
        "frame" => spec.without_finite_watch(),
        "target" => {
            assert_eq!(program.outputs, ["target"], "a target has one output");
            spec
        }
        other => panic!("{other} is no overview entry"),
    };
    Interface::new(
        program
            .inputs
            .iter()
            .map(|i| input(i, &program.entry))
            .collect(),
        program
            .outputs
            .iter()
            .map(|o| Slot::new(&format!("out:{o}"), Ty::F64))
            .collect(),
        vec![spec],
    )
    .expect("the interface")
}

fn checked(program: &Golden) -> Program {
    Program::check(&program.code, &interface(program))
        .unwrap_or_else(|e| panic!("{}: {e}", program.name))
}

#[test]
fn the_golden_holds_a_frame_program_per_source_kind_and_their_targets() {
    let names: Vec<String> = golden().into_iter().map(|p| p.name).collect();
    assert_eq!(
        names,
        [
            "grid.frame",
            "grid.value0",
            "grid.value1",
            "row.frame",
            "cards.frame",
            "cards.value0",
            "in-place.frame",
        ]
    );
}

#[test]
fn every_program_is_checked_against_the_freeze_table_s_interface_within_its_cost() {
    for program in golden().into_iter().chain(default_golden()) {
        let checked = checked(&program);
        let entry = checked.entry(&program.entry).expect("its entry");
        let cost = checked.cost(entry);
        assert!(
            cost > 0 && cost <= u64::from(OVERVIEW_COST),
            "{} costs {cost}",
            program.name
        );
        assert_eq!(checked.slots().len(), program.outputs.len());
        assert!(checked.slots().iter().all(|t| *t == Ty::F64));
    }
}

#[test]
fn the_solver_gives_the_csharp_outputs_bit_for_bit() {
    assert_eq!(solved_runs(golden()), 14);
}

/// O4: the default package's four modes, at fixed times of each.
#[test]
fn the_default_package_s_modes_solve_to_the_csharp_outputs_bit_for_bit() {
    let names: Vec<String> = default_golden().into_iter().map(|p| p.name).collect();
    assert_eq!(
        names,
        [
            "expo.frame",
            "expo.value0",
            "expo.value1",
            "expo.value2",
            "cube.frame",
            "switcher.frame",
            "switcher.value0",
            "switcher.value1",
            "fast-switcher.frame",
            "fast-switcher.value0",
        ]
    );
    assert_eq!(solved_runs(default_golden()), 28);
}

/// A golden of one frame program `p` of one input and two outputs, then `rows`.
fn one_program(rows: &str) -> String {
    format!("program p frame 00\ninputs p open\noutputs p a b\n{rows}")
}

#[test]
fn a_run_with_its_expect_is_read() {
    let programs = golden_of(&one_program("run p 0.5\nexpect 1 2\n"));
    assert_eq!(programs[0].runs, [(vec![0.5], vec![1.0, 2.0])]);
}

#[test]
#[should_panic(expected = "p #0: the expected outputs")]
fn a_short_expect_is_refused() {
    golden_of(&one_program("run p 0.5\nexpect 1\n"));
}

#[test]
#[should_panic(expected = "p #0: the expected outputs")]
fn an_empty_expect_is_refused() {
    golden_of(&one_program("run p 0.5\nexpect\n"));
}

#[test]
#[should_panic(expected = "p #0: the run's inputs")]
fn a_run_with_too_many_inputs_is_refused() {
    golden_of(&one_program("run p 0.5 1\nexpect 1 2\n"));
}

#[test]
#[should_panic(expected = "a run without its expect")]
fn a_missing_final_expect_is_refused() {
    golden_of(&one_program("run p 0.5\nexpect 1 2\nrun p 1\n"));
}

#[test]
#[should_panic(expected = "a run without its expect")]
fn a_run_followed_by_a_run_is_refused() {
    golden_of(&one_program("run p 0.5\nrun p 1\nexpect 1 2\n"));
}

/// Solves every run of `programs` against its C# outputs, bit for bit; how many there were.
fn solved_runs(programs: Vec<Golden>) -> usize {
    let mut solver = Solver::default();
    let mut runs = 0;
    for program in programs {
        let checked = checked(&program);
        let entry = checked.entry(&program.entry).expect("its entry");
        for (n, (inputs, want)) in program.runs.iter().enumerate() {
            assert_eq!(inputs.len(), program.inputs.len(), "{} #{n}", program.name);
            assert_eq!(want.len(), program.outputs.len(), "{} #{n}", program.name);
            // Stale values in the outputs: a frame program stores every one.
            let mut outputs = vec![f64::NAN; program.outputs.len()];
            solver
                .run(&checked, entry, &mut outputs, inputs)
                .unwrap_or_else(|f| panic!("{} #{n}: {f:?}", program.name));
            for (i, (got, want)) in outputs.iter().zip(want).enumerate() {
                assert_eq!(
                    got.to_bits(),
                    want.to_bits(),
                    "{} #{n}: {} is {got:e} in KIR1, {want:e} in C#",
                    program.name,
                    program.outputs[i]
                );
            }
            runs += 1;
        }
    }
    runs
}
