// SPDX-License-Identifier: GPL-3.0-or-later
//! The check of a declared mode (m7-stage4-freeze 1.4, 1.7): what the freeze table refuses,
//! as typed errors the app maps to `RefusedDeclaration` (`OVERVIEW`, `INVALID`).

use std::fmt;

use koke_ir::{Entry, EntrySpec, Interface, IrError, Phase, Program, Slot, Stores, Ty};
use koke_ui::Animation;
use koke_ui::animate::Precision;
use thiserror::Error;

use super::mode::{
    Configured, Drag, Input, ModeInput, ModeParts, On, ProgramParts, Properties, SnapTo, Template,
    ValueParts, Wheel,
};

/// One program's cap, in koke-ir's units (the freeze's 1.7: an overview program).
pub(crate) const PROGRAM_COST: u32 = 8192;
/// The cap of a mode's expanded worst-case cost (1.7; CX2-11).
pub(crate) const TOTAL_COST: u64 = 65_536;
/// Templates of a mode.
pub(crate) const MAX_TEMPLATES: usize = 64;
/// Items a `for_each` draws.
pub(crate) const MAX_ITEMS: usize = 64;
/// A mode's own driven values.
pub(crate) const MODE_VALUES: usize = 8;
/// Each item's driven values.
pub(crate) const ITEM_VALUES: usize = 4;
/// A program's inputs, and a mode's inputs.
pub(crate) const MAX_INPUTS: usize = 64;
/// The one entry of a frame program (m7-plan 4.3: the overview's `frame`).
pub(crate) const ENTRY: &str = "frame";
/// The one entry of a driven value's target program (the SDK's name).
pub(crate) const TARGET_ENTRY: &str = "target";

/// Which of a mode's programs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProgramName {
    Frame,
    /// A mode value's target, by its place.
    ModeValue(usize),
    /// An item value's target, by its place.
    ItemValue(usize),
}

impl ProgramName {
    /// The entry its program has.
    fn entry(self) -> &'static str {
        match self {
            Self::Frame => ENTRY,
            Self::ModeValue(_) | Self::ItemValue(_) => TARGET_ENTRY,
        }
    }
}

impl fmt::Display for ProgramName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame => write!(f, "frame"),
            Self::ModeValue(i) => write!(f, "mode value {i}'s target"),
            Self::ItemValue(i) => write!(f, "item value {i}'s target"),
        }
    }
}

/// Why kokeWM does not take a declared mode.
#[derive(Clone, Debug, PartialEq, Error)]
pub(crate) enum ModeError {
    /// koke-ir refused a program.
    #[error("the {program} program: {error}")]
    Program {
        program: ProgramName,
        error: IrError,
    },
    /// A program costs more than [`PROGRAM_COST`].
    #[error("the {program} program costs {cost} units, over its cap of {cap}")]
    Cost {
        program: ProgramName,
        cost: u64,
        cap: u32,
    },
    /// A program's inputs or outputs are not the ones its place in the mode takes.
    #[error("the {program} program: {what}")]
    Interface { program: ProgramName, what: String },
    /// A template names outputs the frame program does not have.
    #[error("template {template}: {what}")]
    Template { template: usize, what: String },
    /// Over a count's cap.
    #[error("{what}: {count}, at most {cap}")]
    TooMany {
        what: &'static str,
        count: usize,
        cap: usize,
    },
    /// A value out of its range.
    #[error("{0}")]
    Range(String),
    /// The expanded worst-case cost is over [`TOTAL_COST`].
    #[error("the expanded cost is {cost} units, over the cap of {cap}")]
    TotalCost { cost: u64, cap: u64 },
}

/// A program checked against its place's interface.
#[derive(Debug)]
pub(crate) struct Checked {
    pub(crate) program: Program,
    pub(crate) entry: Entry,
    pub(crate) inputs: Vec<Input>,
    pub(crate) cost: u64,
}

/// A driven value, its target program checked.
#[derive(Debug)]
pub(crate) struct CheckedValue {
    pub(crate) target: Checked,
    pub(crate) animation: Animation,
    pub(crate) precision: Precision,
}

/// A mode kokeWM may open: its programs checked, its expanded cost within the cap.
#[derive(Debug)]
pub(crate) struct DeclaredMode {
    pub(crate) id: u32,
    /// kokeWM's revision of the ID (J-6354).
    pub(crate) revision: u64,
    pub(crate) properties: Properties,
    pub(crate) background: Configured<u32>,
    pub(crate) templates: Vec<Template>,
    pub(crate) frame: Checked,
    pub(crate) inputs: Vec<ModeInput>,
    pub(crate) drag: Option<Drag>,
    pub(crate) wheel: Option<Wheel>,
    pub(crate) open_animation: Configured<Animation>,
    pub(crate) mode_values: Vec<CheckedValue>,
    pub(crate) item_values: Vec<CheckedValue>,
    pub(crate) pointer_chooses: bool,
    /// Its expanded worst-case cost (CX2-11).
    pub(crate) total_cost: u64,
}

impl DeclaredMode {
    /// Checks `parts`, mode `id`'s of `revision`: the counts' caps; each program by koke-ir
    /// against the interface of its place (one entry, `frame` or a target's `target`, f64
    /// outputs, at most [`PROGRAM_COST`]; a target program one output and no driven value;
    /// driven values in range); the templates' output places; the ranges of the drag, the
    /// wheel and the inputs; and the expanded worst-case cost: per template its frame program's cost (times
    /// the source's maximum items for a `for_each`), plus each mode value's target, plus each
    /// item value's target times the maximum items, at most [`TOTAL_COST`].
    pub(crate) fn check(id: u32, revision: u64, parts: ModeParts) -> Result<Self, ModeError> {
        too_many("templates", parts.templates.len(), MAX_TEMPLATES)?;
        too_many("mode values", parts.mode_values.len(), MODE_VALUES)?;
        too_many("item values", parts.item_values.len(), ITEM_VALUES)?;
        too_many("inputs", parts.inputs.len(), MAX_INPUTS)?;
        let values = parts.mode_values.len() + parts.item_values.len();
        let frame = checked(ProgramName::Frame, &parts.frame, None, Some(values))?;
        let outputs = frame.program.slots().len();
        for (template, t) in parts.templates.iter().enumerate() {
            let places = [
                ("transform", Some(t.transform), 9),
                ("tint", t.tint, 2),
                ("depth", t.depth, 1),
            ];
            for (what, place, width) in places {
                if let Some(place) = place
                    && place.checked_add(width).is_none_or(|end| end > outputs)
                {
                    return Err(ModeError::Template {
                        template,
                        what: format!("its {what} at {place} is past the {outputs} outputs"),
                    });
                }
            }
        }
        check_ranges(&parts)?;
        let target = |name: ProgramName, value: &ValueParts| {
            Ok::<_, ModeError>(CheckedValue {
                target: checked(name, &value.target, Some(1), None)?,
                animation: value.animation.clone(),
                precision: value.precision,
            })
        };
        let mode_values = (parts.mode_values.iter().enumerate())
            .map(|(i, v)| target(ProgramName::ModeValue(i), v))
            .collect::<Result<Vec<_>, _>>()?;
        let item_values = (parts.item_values.iter().enumerate())
            .map(|(i, v)| target(ProgramName::ItemValue(i), v))
            .collect::<Result<Vec<_>, _>>()?;
        let items = parts.properties.source.max_items() as u64;
        let runs: u64 = (parts.templates.iter())
            .map(|t| if t.for_each { items } else { 1 })
            .sum();
        let total = runs * frame.cost
            + mode_values.iter().map(|v| v.target.cost).sum::<u64>()
            + items * item_values.iter().map(|v| v.target.cost).sum::<u64>();
        if total > TOTAL_COST {
            return Err(ModeError::TotalCost {
                cost: total,
                cap: TOTAL_COST,
            });
        }
        Ok(Self {
            id,
            revision,
            properties: parts.properties,
            background: parts.background,
            templates: parts.templates,
            frame,
            inputs: parts.inputs,
            drag: parts.drag,
            wheel: parts.wheel,
            open_animation: parts.open_animation,
            mode_values,
            item_values,
            pointer_chooses: parts.pointer_chooses,
            total_cost: total,
        })
    }
}

fn too_many(what: &'static str, count: usize, cap: usize) -> Result<(), ModeError> {
    if count > cap {
        return Err(ModeError::TooMany { what, count, cap });
    }
    Ok(())
}

/// The slot count a KIR1 program's head gives (0 without one: koke-ir then refuses it).
fn slot_count(code: &[u8]) -> usize {
    match code.get(..6) {
        Some(head) if head[..4] == *b"KIR1" => usize::from(u16::from_le_bytes([head[4], head[5]])),
        _ => 0,
    }
}

/// `parts` checked by koke-ir as program `name`: `outputs` f64 outputs (None: as many as its
/// head says), reading driven values below `values` (None: none).
fn checked(
    name: ProgramName,
    parts: &ProgramParts,
    outputs: Option<usize>,
    values: Option<usize>,
) -> Result<Checked, ModeError> {
    let interface_error = |what: String| ModeError::Interface {
        program: name,
        what,
    };
    too_many("a program's inputs", parts.inputs.len(), MAX_INPUTS)?;
    let mut inputs = Vec::with_capacity(parts.inputs.len());
    for (i, input) in parts.inputs.iter().enumerate() {
        let label = format!("input {i}");
        match (input, values) {
            (Input::Symbol(_), _) => inputs.push(koke_ir::Input::frame(&label)),
            (Input::Config(path), _) if !path.is_empty() => {
                inputs.push(koke_ir::Input::start(&label));
            }
            (Input::Config(_), _) => return Err(interface_error(format!("{label} names no path"))),
            (Input::Value(v), Some(values)) if *v < values => {
                inputs.push(koke_ir::Input::frame(&label));
            }
            (Input::Value(v), Some(values)) => {
                return Err(interface_error(format!(
                    "{label} reads driven value {v} of {values}"
                )));
            }
            (Input::Value(_), None) => {
                return Err(interface_error(format!("{label} reads a driven value")));
            }
        }
    }
    let head = slot_count(&parts.code);
    if let Some(outputs) = outputs
        && head != 0
        && head != outputs
    {
        return Err(interface_error(format!(
            "it has {head} outputs, not {outputs}"
        )));
    }
    let slots = (0..outputs.unwrap_or(head))
        .map(|i| Slot::new(&format!("output {i}"), Ty::F64))
        .collect();
    let entry_name = name.entry();
    let spec = EntrySpec::new(entry_name, Phase::Frame, Stores::EverySlot, PROGRAM_COST)
        .without_finite_watch();
    let program_error = |error: IrError| match error {
        IrError::OverCost { cost, cap, .. } => ModeError::Cost {
            program: name,
            cost,
            cap,
        },
        error => ModeError::Program {
            program: name,
            error,
        },
    };
    let interface = Interface::new(inputs, slots, vec![spec]).map_err(program_error)?;
    let program = Program::check(&parts.code, &interface).map_err(program_error)?;
    let entry = program
        .entry(entry_name)
        .ok_or_else(|| program_error(IrError::MissingEntry(entry_name.into())))?;
    Ok(Checked {
        cost: program.cost(entry),
        program,
        entry,
        inputs: parts.inputs.clone(),
    })
}

/// The ranges the freeze gives the drag, the wheel and the inputs.
fn check_ranges(parts: &ModeParts) -> Result<(), ModeError> {
    let range = |what: String| Err(ModeError::Range(what));
    if let Some(drag) = &parts.drag {
        match drag.snap {
            SnapTo::Pages(paging) if !(paging.period.is_finite() && paging.period > 0.0) => {
                return range(format!(
                    "the paging period {} is not above 0",
                    paging.period
                ));
            }
            SnapTo::Multiple(m) if !(m.is_finite() && m > 0.0) => {
                return range(format!("the snap {m} is not above 0"));
            }
            _ => {}
        }
    }
    if let Some(wheel) = &parts.wheel
        && !(wheel.min.is_finite() && wheel.max.is_finite() && wheel.min <= wheel.max)
    {
        return range(format!("the wheel's range {}..{}", wheel.min, wheel.max));
    }
    for input in &parts.inputs {
        match input.on {
            On::Click(place) | On::Drop(place) if place >= parts.templates.len() => {
                return range(format!("an input on template {place}, which is not there"));
            }
            _ => {}
        }
        if input.action == super::mode::Action::Number(0) {
            return range("a number 0 (numbers count from 1)".into());
        }
    }
    Ok(())
}
