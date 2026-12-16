// SPDX-License-Identifier: GPL-3.0-or-later
//! Version 4's simulations and their rules, to their prost messages and back.

use super::{WireError, each, pb, required};
use crate::contract::{
    DeclareSimulation, IrProgram, SimulationBody, SimulationChoice, SimulationId, SimulationMesh,
    SimulationRule, SimulationSymbol, WindowMatch,
};
use pb::simulation_rule;

wire_enum!(pub(super) simulation_symbol: SimulationSymbol <-> SimulationSymbol {
    RestLeft, RestTop, RestRight, RestBottom, AnchorX, AnchorY, PointerX, PointerY,
    PointerVelocityX, PointerVelocityY, Dt, Scale
});

impl From<SimulationId> for pb::SimulationId {
    fn from(SimulationId(value): SimulationId) -> Self {
        Self { value }
    }
}

impl From<pb::SimulationId> for SimulationId {
    fn from(pb::SimulationId { value }: pb::SimulationId) -> Self {
        Self(value)
    }
}

impl From<SimulationMesh> for pb::SimulationMesh {
    fn from(
        SimulationMesh {
            position,
            velocity,
            velocity_unit,
        }: SimulationMesh,
    ) -> Self {
        Self {
            position,
            velocity,
            velocity_unit,
        }
    }
}

impl From<pb::SimulationMesh> for SimulationMesh {
    fn from(
        pb::SimulationMesh {
            position,
            velocity,
            velocity_unit,
        }: pb::SimulationMesh,
    ) -> Self {
        Self {
            position,
            velocity,
            velocity_unit,
        }
    }
}

fn program(program: Option<pb::IrProgram>) -> Result<Option<IrProgram>, WireError> {
    program.map(IrProgram::try_from).transpose()
}

impl From<SimulationBody> for pb::SimulationBody {
    fn from(
        SimulationBody {
            f64_slots,
            i32_slots,
            mesh,
            init,
            step,
            grab,
            drag,
            release,
            resize,
            scale,
            jump,
            reach,
            settle_ms,
        }: SimulationBody,
    ) -> Self {
        Self {
            f64_slots,
            i32_slots,
            mesh: mesh.map(Into::into),
            init: init.map(Into::into),
            step: step.map(Into::into),
            grab: grab.map(Into::into),
            drag: drag.map(Into::into),
            release: release.map(Into::into),
            resize: resize.map(Into::into),
            scale: scale.map(Into::into),
            jump: jump.map(Into::into),
            reach,
            settle_ms,
        }
    }
}

impl TryFrom<pb::SimulationBody> for SimulationBody {
    type Error = WireError;

    fn try_from(
        pb::SimulationBody {
            f64_slots,
            i32_slots,
            mesh,
            init,
            step,
            grab,
            drag,
            release,
            resize,
            scale,
            jump,
            reach,
            settle_ms,
        }: pb::SimulationBody,
    ) -> Result<Self, WireError> {
        Ok(Self {
            f64_slots,
            i32_slots,
            mesh: mesh.map(Into::into),
            init: program(init)?,
            step: program(step)?,
            grab: program(grab)?,
            drag: program(drag)?,
            release: program(release)?,
            resize: program(resize)?,
            scale: program(scale)?,
            jump: program(jump)?,
            reach,
            settle_ms,
        })
    }
}

impl From<DeclareSimulation> for pb::DeclareSimulation {
    fn from(
        DeclareSimulation {
            id,
            body,
            default_package,
        }: DeclareSimulation,
    ) -> Self {
        Self {
            id: Some(id.into()),
            body: body.map(Into::into),
            default_package,
        }
    }
}

impl TryFrom<pb::DeclareSimulation> for DeclareSimulation {
    type Error = WireError;

    fn try_from(
        pb::DeclareSimulation {
            id,
            body,
            default_package,
        }: pb::DeclareSimulation,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "DeclareSimulation.id")?.into(),
            body: body.map(SimulationBody::try_from).transpose()?,
            default_package,
        })
    }
}

impl From<SimulationRule> for pb::SimulationRule {
    fn from(
        SimulationRule {
            window_match,
            choice,
            enabled_by_config,
        }: SimulationRule,
    ) -> Self {
        let kind = match choice {
            SimulationChoice::Simulation(id) => simulation_rule::Kind::Simulation(id.into()),
            SimulationChoice::Effect(id) => simulation_rule::Kind::Effect(id.into()),
            SimulationChoice::None => simulation_rule::Kind::None(pb::Empty {}),
        };
        Self {
            r#match: window_match.map(Into::into),
            enabled_by_config: enabled_by_config.unwrap_or_default(),
            kind: Some(kind),
        }
    }
}

impl TryFrom<pb::SimulationRule> for SimulationRule {
    type Error = WireError;

    fn try_from(
        pb::SimulationRule {
            r#match,
            enabled_by_config,
            kind,
        }: pb::SimulationRule,
    ) -> Result<Self, WireError> {
        let choice = match required(kind, "SimulationRule.kind")? {
            simulation_rule::Kind::Simulation(id) => SimulationChoice::Simulation(id.into()),
            simulation_rule::Kind::Effect(id) => SimulationChoice::Effect(id.into()),
            simulation_rule::Kind::None(pb::Empty {}) => SimulationChoice::None,
        };
        Ok(Self {
            window_match: r#match.map(WindowMatch::try_from).transpose()?,
            choice,
            enabled_by_config: (!enabled_by_config.is_empty()).then_some(enabled_by_config),
        })
    }
}

impl From<Vec<SimulationRule>> for pb::SetSimulationRules {
    fn from(rules: Vec<SimulationRule>) -> Self {
        Self {
            rules: rules.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<pb::SetSimulationRules> for Vec<SimulationRule> {
    type Error = WireError;

    fn try_from(
        pb::SetSimulationRules { rules }: pb::SetSimulationRules,
    ) -> Result<Self, WireError> {
        each(rules)
    }
}
