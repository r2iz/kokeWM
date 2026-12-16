// SPDX-License-Identifier: GPL-3.0-or-later
//! A simulation the policy declared (ADR-032 decision 14; m7-plan 4.5; the stage-4 freeze
//! table 1.3), checked against the shape kokeWM runs: its state's slots, the mesh it gives,
//! and one KIR1 program per entry, each checked by koke-ir against the entry's interface.
//!
//! | Rule | Refused with |
//! |---|---|
//! | `init`, `step`, `grab` and `release` are there; `drag`, `resize`, `scale` and `jump` may be left out | [`SimulationError::MissingEntry`] |
//! | each program is KIR1 of that one entry over the state (the f64 slots, then the i32 ones) and its inputs (symbols and named values), every stored f64 watched | [`SimulationError::Program`] |
//! | `step` costs at most 4,096 units, every other entry 8,192 | [`SimulationError::OverCost`] |
//! | at most 1,024 slots | [`SimulationError::TooManySlots`] |
//! | the mesh names 32 position and 32 velocity slots, each an f64 slot | [`SimulationError::MeshPoints`], [`SimulationError::MeshSlot`] |
//! | the velocity unit is finite and above 0 | [`SimulationError::VelocityUnit`] |
//! | reach is a number; it is clamped to 0..=2,048 logical px | [`SimulationError::Reach`] |
//! | settle is clamped to at most 3,000 ms | — |

use std::collections::BTreeMap;

use koke_ir::{Entry, EntrySpec, Input, Interface, IrError, Phase, Program, Slot, Stores, Ty};

/// The most slots a simulation's state holds (f64 and i32 together).
pub const MAX_SLOTS: u32 = 1024;
/// The most a `step` may cost, in koke-ir's units.
pub const STEP_COST: u32 = 4096;
/// The most any other entry (an event's) may cost, in koke-ir's units.
pub const EVENT_COST: u32 = 8192;
/// The farthest control points may leave the rest rectangle, logical px (U3, J-6424).
pub const MAX_REACH: f64 = 2048.0;
/// The longest sim time from a release to rest, ms (and a declaration's default).
pub const MAX_SETTLE_MS: u32 = 3000;
/// Control points of the mesh a simulation gives.
pub(crate) const MESH_POINTS: usize = 16;

/// A simulation's entries (the freeze table 1.3's `SimulationBody`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SimEntry {
    /// The state at rest on the rest rectangle (and every forced rest).
    Init,
    /// One 1/240 s step.
    Step,
    /// The pointer grabs the window at the anchor.
    Grab,
    /// The window's rectangle moved (left out: only the inputs follow).
    Drag,
    /// The pointer lets go.
    Release,
    /// The rectangle changed size (left out: only the inputs follow).
    Resize,
    /// The scale changed (left out: only the input follows).
    Scale,
    /// The simulation's clock jumped (left out: `init` on the new rest rectangle).
    Jump,
}

impl SimEntry {
    /// Every entry, in the freeze table's order.
    pub const ALL: [SimEntry; 8] = [
        SimEntry::Init,
        SimEntry::Step,
        SimEntry::Grab,
        SimEntry::Drag,
        SimEntry::Release,
        SimEntry::Resize,
        SimEntry::Scale,
        SimEntry::Jump,
    ];

    /// The entry's name in its program.
    pub fn name(self) -> &'static str {
        match self {
            SimEntry::Init => "init",
            SimEntry::Step => "step",
            SimEntry::Grab => "grab",
            SimEntry::Drag => "drag",
            SimEntry::Release => "release",
            SimEntry::Resize => "resize",
            SimEntry::Scale => "scale",
            SimEntry::Jump => "jump",
        }
    }

    /// Whether a simulation must have it.
    pub fn required(self) -> bool {
        matches!(
            self,
            SimEntry::Init | SimEntry::Step | SimEntry::Grab | SimEntry::Release
        )
    }

    /// The most it may cost, in koke-ir's units.
    pub fn cost_cap(self) -> u32 {
        if self == SimEntry::Step {
            STEP_COST
        } else {
            EVENT_COST
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// What kokeWM gives a simulation's entries (the freeze table 1.3's `SimulationSymbol`, in
/// its order).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SimSymbol {
    /// The rest rectangle's left edge, global logical px.
    RestLeft,
    /// Its top edge.
    RestTop,
    /// Its right edge.
    RestRight,
    /// Its bottom edge.
    RestBottom,
    /// Where the pointer grabbed the window, global logical px (it stays until the next grab).
    AnchorX,
    /// The anchor's y.
    AnchorY,
    /// The pointer: the anchor carried as the rest rectangle moved since the grab.
    PointerX,
    /// The pointer's y.
    PointerY,
    /// The pointer's velocity, logical px/s (0 once it has not moved for 50 ms).
    PointerVelocityX,
    /// Its y.
    PointerVelocityY,
    /// One step: 1/240 s.
    Dt,
    /// The scale whose physical pixels judge rest.
    Scale,
}

impl SimSymbol {
    /// Every symbol, in the freeze table's order.
    pub const ALL: [SimSymbol; 12] = [
        SimSymbol::RestLeft,
        SimSymbol::RestTop,
        SimSymbol::RestRight,
        SimSymbol::RestBottom,
        SimSymbol::AnchorX,
        SimSymbol::AnchorY,
        SimSymbol::PointerX,
        SimSymbol::PointerY,
        SimSymbol::PointerVelocityX,
        SimSymbol::PointerVelocityY,
        SimSymbol::Dt,
        SimSymbol::Scale,
    ];

    /// The symbol's name (as the SDK's golden spells it).
    pub fn name(self) -> &'static str {
        match self {
            SimSymbol::RestLeft => "rest_left",
            SimSymbol::RestTop => "rest_top",
            SimSymbol::RestRight => "rest_right",
            SimSymbol::RestBottom => "rest_bottom",
            SimSymbol::AnchorX => "anchor_x",
            SimSymbol::AnchorY => "anchor_y",
            SimSymbol::PointerX => "pointer_x",
            SimSymbol::PointerY => "pointer_y",
            SimSymbol::PointerVelocityX => "pointer_velocity_x",
            SimSymbol::PointerVelocityY => "pointer_velocity_y",
            SimSymbol::Dt => "dt",
            SimSymbol::Scale => "scale",
        }
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// One input of an entry's program.
#[derive(Clone, Debug, PartialEq)]
pub enum SimInput {
    /// A value kokeWM gives.
    Symbol(SimSymbol),
    /// A value by its name (a config.toml path), which the caller resolves when a window's
    /// simulation starts ([`crate::IrSimulation::new`]).
    Named(String),
}

impl SimInput {
    fn name(&self) -> String {
        match self {
            SimInput::Symbol(symbol) => symbol.name().to_owned(),
            SimInput::Named(name) => format!("config:{name}"),
        }
    }
}

/// One entry's program as the caller hands it.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryProgram {
    /// KIR1 of one entry, named as the entry.
    pub code: Vec<u8>,
    /// What it reads, in its inputs' order.
    pub inputs: Vec<SimInput>,
}

/// Where the mesh is in the state.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshLayout {
    /// The 16 control points' positions, row by row: 32 slots, x0, y0, x1, y1, …
    pub position: Vec<u32>,
    /// Their velocities' 32 slots, in the same order.
    pub velocity: Vec<u32>,
    /// Logical px/s per unit of a velocity slot.
    pub velocity_unit: f64,
}

/// A simulation as the caller hands it (the freeze table 1.3's `SimulationBody`, its
/// programs and named values still unchecked).
#[derive(Clone, Debug, PartialEq)]
pub struct SimulationParts {
    /// The state's f64 slots, which come first.
    pub f64_slots: u32,
    /// Its i32 slots, after them.
    pub i32_slots: u32,
    /// Where the mesh is.
    pub mesh: MeshLayout,
    /// Its entries' programs.
    pub entries: BTreeMap<SimEntry, EntryProgram>,
    /// How far control points may leave the rest rectangle, logical px.
    pub reach: f64,
    /// The most sim time from a release to rest, ms (`None`: the most).
    pub settle_ms: Option<u32>,
}

/// Why a simulation is refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SimulationError {
    /// A required entry is missing.
    #[error("the simulation has no {} entry", .0.name())]
    MissingEntry(SimEntry),
    /// An entry's program is not one koke-ir takes for it.
    #[error("the simulation's {} program: {error}", entry.name())]
    Program {
        /// The entry.
        entry: SimEntry,
        /// koke-ir's refusal.
        error: IrError,
    },
    /// An entry costs more than its cap.
    #[error("the simulation's {} costs {cost} units, over its cap of {cap}", entry.name())]
    OverCost {
        /// The entry.
        entry: SimEntry,
        /// Its cost.
        cost: u64,
        /// Its cap.
        cap: u32,
    },
    /// The state has more than [`MAX_SLOTS`] slots.
    #[error("the simulation has {0} slots, over {MAX_SLOTS}")]
    TooManySlots(u64),
    /// The mesh does not name 32 position and 32 velocity slots.
    #[error("the mesh names {position} position and {velocity} velocity slots, not 32 each")]
    MeshPoints {
        /// How many position slots it names.
        position: usize,
        /// How many velocity slots it names.
        velocity: usize,
    },
    /// The mesh names a slot that is not one of the f64 slots.
    #[error("the mesh names slot {0}, which is not an f64 slot")]
    MeshSlot(u32),
    /// The velocity unit is not finite or not above 0.
    #[error("the velocity unit {0} is not a finite number above 0")]
    VelocityUnit(f64),
    /// The reach is not a number.
    #[error("the reach is not a number")]
    Reach,
}

/// A checked simulation (immutable: windows hold it by an `Arc` while they run it).
#[derive(Debug)]
pub struct DeclaredSimulation {
    slots: usize,
    position: [usize; 2 * MESH_POINTS],
    velocity: [usize; 2 * MESH_POINTS],
    velocity_unit: f64,
    reach: f64,
    settle_ms: u32,
    entries: [Option<CheckedEntry>; 8],
}

/// One entry's checked program and what it reads.
#[derive(Debug)]
pub(crate) struct CheckedEntry {
    pub(crate) program: Program,
    pub(crate) entry: Entry,
    pub(crate) inputs: Vec<SimInput>,
}

impl DeclaredSimulation {
    /// Checks `parts` (the module's table).
    pub fn check(parts: SimulationParts) -> Result<DeclaredSimulation, SimulationError> {
        let slots = u64::from(parts.f64_slots) + u64::from(parts.i32_slots);
        if slots > u64::from(MAX_SLOTS) {
            return Err(SimulationError::TooManySlots(slots));
        }
        let mesh_slots = |names: &[u32]| -> Result<[usize; 2 * MESH_POINTS], SimulationError> {
            let mut out = [0; 2 * MESH_POINTS];
            for (out, &slot) in out.iter_mut().zip(names) {
                if slot >= parts.f64_slots {
                    return Err(SimulationError::MeshSlot(slot));
                }
                *out = slot as usize;
            }
            Ok(out)
        };
        let mesh = &parts.mesh;
        if mesh.position.len() != 2 * MESH_POINTS || mesh.velocity.len() != 2 * MESH_POINTS {
            return Err(SimulationError::MeshPoints {
                position: mesh.position.len(),
                velocity: mesh.velocity.len(),
            });
        }
        let position = mesh_slots(&mesh.position)?;
        let velocity = mesh_slots(&mesh.velocity)?;
        if !(mesh.velocity_unit.is_finite() && mesh.velocity_unit > 0.0) {
            return Err(SimulationError::VelocityUnit(mesh.velocity_unit));
        }
        if parts.reach.is_nan() {
            return Err(SimulationError::Reach);
        }
        if let Some(missing) = SimEntry::ALL
            .into_iter()
            .find(|e| e.required() && !parts.entries.contains_key(e))
        {
            return Err(SimulationError::MissingEntry(missing));
        }
        let state: Vec<Slot> = (0..parts.f64_slots)
            .map(|i| Slot::new(&format!("f{i}"), Ty::F64))
            .chain((0..parts.i32_slots).map(|i| Slot::new(&format!("i{i}"), Ty::I32)))
            .collect();
        let mut entries: [Option<CheckedEntry>; 8] = Default::default();
        for (&entry, program) in &parts.entries {
            entries[entry.index()] = Some(check_entry(entry, program, &state)?);
        }
        Ok(DeclaredSimulation {
            slots: slots as usize,
            position,
            velocity,
            velocity_unit: mesh.velocity_unit,
            reach: parts.reach.clamp(0.0, MAX_REACH),
            settle_ms: parts.settle_ms.unwrap_or(MAX_SETTLE_MS).min(MAX_SETTLE_MS),
            entries,
        })
    }

    /// How many slots the state holds.
    pub fn slots(&self) -> usize {
        self.slots
    }

    /// Whether it has `entry`.
    pub fn has(&self, entry: SimEntry) -> bool {
        self.entries[entry.index()].is_some()
    }

    /// What `entry` costs in koke-ir's units (0 if it is left out).
    pub fn cost(&self, entry: SimEntry) -> u64 {
        self.entry(entry)
            .map_or(0, |checked| checked.program.cost(checked.entry))
    }

    /// How far control points may leave the rest rectangle, logical px (0..=[`MAX_REACH`]).
    pub fn reach(&self) -> f64 {
        self.reach
    }

    /// The most sim time from a release to rest, ms.
    pub fn settle_ms(&self) -> u32 {
        self.settle_ms
    }

    pub(crate) fn entry(&self, entry: SimEntry) -> Option<&CheckedEntry> {
        self.entries[entry.index()].as_ref()
    }

    pub(crate) fn position_slots(&self) -> &[usize; 2 * MESH_POINTS] {
        &self.position
    }

    pub(crate) fn velocity_slots(&self) -> &[usize; 2 * MESH_POINTS] {
        &self.velocity
    }

    pub(crate) fn velocity_unit(&self) -> f64 {
        self.velocity_unit
    }
}

fn check_entry(
    entry: SimEntry,
    program: &EntryProgram,
    state: &[Slot],
) -> Result<CheckedEntry, SimulationError> {
    let refused = |error| SimulationError::Program { entry, error };
    let inputs = program
        .inputs
        .iter()
        .map(|input| Input::frame(&input.name()))
        .collect();
    let spec = EntrySpec::new(
        entry.name(),
        Phase::Frame,
        Stores::AnySlot,
        entry.cost_cap(),
    );
    let interface = Interface::new(inputs, state.to_vec(), vec![spec]).map_err(refused)?;
    let checked = Program::check(&program.code, &interface).map_err(|error| match error {
        IrError::OverCost { cost, cap, .. } => SimulationError::OverCost { entry, cost, cap },
        error => refused(error),
    })?;
    let at = checked
        .entry(entry.name())
        .expect("the interface's one entry is required");
    Ok(CheckedEntry {
        program: checked,
        entry: at,
        inputs: program.inputs.clone(),
    })
}

#[cfg(test)]
mod tests;
