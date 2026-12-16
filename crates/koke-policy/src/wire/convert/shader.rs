// SPDX-License-Identifier: GPL-3.0-or-later
//! Version 4's shaders (`DeclareShader`, `ShaderRejected`), to their prost messages and back.
//! A `DeclareShader` of a kind this side does not know is read (its kind kept as the wire's
//! value): the check refuses it naming its key (m7-stage4-freeze 1.5's refusal table).

use super::{WireError, pb};
use crate::contract::{DeclareShader, ShaderKind, ShaderRejected, ShaderRejection};

wire_enum!(shader_rejection: ShaderRejection <-> ShaderRejection {
    Form, Invalid, Loop, Limit, Interface, UnrollBudget, CompileBudget, NoTools, Driver, Quarantined
});

impl From<ShaderKind> for pb::ShaderKind {
    fn from(kind: ShaderKind) -> Self {
        match kind {
            ShaderKind::WindowPlane => Self::WindowPlane,
            ShaderKind::WindowMesh => Self::WindowMesh,
            ShaderKind::UiFill => Self::UiFill,
        }
    }
}

/// The kind of the wire's `value`; `Err(value)` for UNSPECIFIED and values this side does not
/// know.
fn shader_kind(value: i32) -> Result<ShaderKind, i32> {
    match pb::ShaderKind::try_from(value) {
        Ok(pb::ShaderKind::WindowPlane) => Ok(ShaderKind::WindowPlane),
        Ok(pb::ShaderKind::WindowMesh) => Ok(ShaderKind::WindowMesh),
        Ok(pb::ShaderKind::UiFill) => Ok(ShaderKind::UiFill),
        Ok(pb::ShaderKind::Unspecified) | Err(_) => Err(value),
    }
}

impl From<DeclareShader> for pb::DeclareShader {
    fn from(
        DeclareShader {
            key,
            abi,
            kind,
            spirv,
        }: DeclareShader,
    ) -> Self {
        Self {
            key,
            abi,
            kind: kind.map_or_else(|value| value, |k| pb::ShaderKind::from(k) as i32),
            spirv,
        }
    }
}

impl From<pb::DeclareShader> for DeclareShader {
    fn from(
        pb::DeclareShader {
            key,
            abi,
            kind,
            spirv,
        }: pb::DeclareShader,
    ) -> Self {
        Self {
            key,
            abi,
            kind: shader_kind(kind),
            spirv,
        }
    }
}

impl From<ShaderRejected> for pb::ShaderRejected {
    fn from(ShaderRejected { key, reason, log }: ShaderRejected) -> Self {
        Self {
            key,
            reason: pb::ShaderRejection::from(reason) as i32,
            log,
        }
    }
}

impl TryFrom<pb::ShaderRejected> for ShaderRejected {
    type Error = WireError;

    fn try_from(
        pb::ShaderRejected { key, reason, log }: pb::ShaderRejected,
    ) -> Result<Self, WireError> {
        Ok(Self {
            key,
            reason: shader_rejection(reason, "ShaderRejected.reason")?,
            log,
        })
    }
}
