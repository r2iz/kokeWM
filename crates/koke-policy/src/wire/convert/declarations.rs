// SPDX-License-Identifier: GPL-3.0-or-later
//! Groups, snap zones and what kokeWM refused of the policy's declarations (version 2).

use super::super::WireError;
use super::super::pb;
use super::super::pb::snap_result;
use super::animation::spec;
use super::required;
use crate::contract::{
    DeclarationKind, DeclarationRefusal, FractionRect, GridCell, GroupDecl, GroupId,
    RefusedDeclaration, SnapEdge, SnapResult, SnapTrigger, SnapZone, SnapZoneId,
};

impl From<GroupId> for pb::GroupId {
    fn from(GroupId(value): GroupId) -> Self {
        Self { value }
    }
}

impl From<pb::GroupId> for GroupId {
    fn from(pb::GroupId { value }: pb::GroupId) -> Self {
        Self(value)
    }
}

impl From<SnapZoneId> for pb::SnapZoneId {
    fn from(SnapZoneId(value): SnapZoneId) -> Self {
        Self { value }
    }
}

impl From<pb::SnapZoneId> for SnapZoneId {
    fn from(pb::SnapZoneId { value }: pb::SnapZoneId) -> Self {
        Self(value)
    }
}

impl From<GridCell> for pb::GridCell {
    fn from(GridCell { column, row }: GridCell) -> Self {
        Self { column, row }
    }
}

impl From<pb::GridCell> for GridCell {
    fn from(pb::GridCell { column, row }: pb::GridCell) -> Self {
        Self { column, row }
    }
}

impl From<GroupDecl> for pb::GroupDecl {
    fn from(
        GroupDecl {
            id,
            name,
            output,
            cell,
        }: GroupDecl,
    ) -> Self {
        Self {
            id: Some(id.into()),
            name,
            output: output.map(Into::into),
            cell: cell.map(Into::into),
        }
    }
}

impl TryFrom<pb::GroupDecl> for GroupDecl {
    type Error = WireError;

    fn try_from(
        pb::GroupDecl {
            id,
            name,
            output,
            cell,
        }: pb::GroupDecl,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "GroupDecl.id")?.into(),
            name,
            output: output.map(Into::into),
            cell: cell.map(Into::into),
        })
    }
}

impl From<SnapEdge> for pb::SnapEdge {
    fn from(edge: SnapEdge) -> Self {
        match edge {
            SnapEdge::Top => Self::Top,
            SnapEdge::Bottom => Self::Bottom,
            SnapEdge::Left => Self::Left,
            SnapEdge::Right => Self::Right,
            SnapEdge::TopLeft => Self::TopLeft,
            SnapEdge::TopRight => Self::TopRight,
            SnapEdge::BottomLeft => Self::BottomLeft,
            SnapEdge::BottomRight => Self::BottomRight,
        }
    }
}

pub(super) fn snap_edge(value: i32, field: &'static str) -> Result<SnapEdge, WireError> {
    match pb::SnapEdge::try_from(value) {
        Ok(pb::SnapEdge::Top) => Ok(SnapEdge::Top),
        Ok(pb::SnapEdge::Bottom) => Ok(SnapEdge::Bottom),
        Ok(pb::SnapEdge::Left) => Ok(SnapEdge::Left),
        Ok(pb::SnapEdge::Right) => Ok(SnapEdge::Right),
        Ok(pb::SnapEdge::TopLeft) => Ok(SnapEdge::TopLeft),
        Ok(pb::SnapEdge::TopRight) => Ok(SnapEdge::TopRight),
        Ok(pb::SnapEdge::BottomLeft) => Ok(SnapEdge::BottomLeft),
        Ok(pb::SnapEdge::BottomRight) => Ok(SnapEdge::BottomRight),
        Ok(pb::SnapEdge::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<SnapTrigger> for pb::SnapTrigger {
    fn from(
        SnapTrigger {
            edge,
            depth,
            corner,
            inner_edges,
        }: SnapTrigger,
    ) -> Self {
        Self {
            edge: pb::SnapEdge::from(edge) as i32,
            depth,
            corner,
            inner_edges,
        }
    }
}

impl TryFrom<pb::SnapTrigger> for SnapTrigger {
    type Error = WireError;

    fn try_from(
        pb::SnapTrigger {
            edge,
            depth,
            corner,
            inner_edges,
        }: pb::SnapTrigger,
    ) -> Result<Self, WireError> {
        Ok(Self {
            edge: snap_edge(edge, "SnapTrigger.edge")?,
            depth,
            corner,
            inner_edges,
        })
    }
}

impl From<FractionRect> for pb::FractionRect {
    fn from(
        FractionRect {
            x,
            y,
            width,
            height,
        }: FractionRect,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl From<pb::FractionRect> for FractionRect {
    fn from(
        pb::FractionRect {
            x,
            y,
            width,
            height,
        }: pb::FractionRect,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl From<SnapResult> for pb::SnapResult {
    fn from(result: SnapResult) -> Self {
        let kind = match result {
            SnapResult::Maximize => snap_result::Kind::Maximize(pb::Empty {}),
            SnapResult::Rect(rect) => snap_result::Kind::Rect(rect.into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::SnapResult> for SnapResult {
    type Error = WireError;

    fn try_from(pb::SnapResult { kind }: pb::SnapResult) -> Result<Self, WireError> {
        Ok(match required(kind, "SnapResult.kind")? {
            snap_result::Kind::Maximize(pb::Empty {}) => Self::Maximize,
            snap_result::Kind::Rect(rect) => Self::Rect(rect.into()),
        })
    }
}

impl From<SnapZone> for pb::SnapZone {
    /// No heads go as no selector: both are every output.
    fn from(
        SnapZone {
            id,
            outputs,
            trigger,
            result,
            transition,
        }: SnapZone,
    ) -> Self {
        Self {
            id: Some(id.into()),
            outputs: (!outputs.is_empty()).then(|| pb::OutputSelector {
                heads: outputs.into_iter().map(Into::into).collect(),
            }),
            trigger: Some(trigger.into()),
            result: Some(result.into()),
            transition: transition.map(Into::into),
        }
    }
}

impl TryFrom<pb::SnapZone> for SnapZone {
    type Error = WireError;

    fn try_from(
        pb::SnapZone {
            id,
            outputs,
            trigger,
            result,
            transition,
        }: pb::SnapZone,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "SnapZone.id")?.into(),
            outputs: outputs
                .map(|pb::OutputSelector { heads }| heads.into_iter().map(Into::into).collect())
                .unwrap_or_default(),
            trigger: required(trigger, "SnapZone.trigger")?.try_into()?,
            result: required(result, "SnapZone.result")?.try_into()?,
            transition: spec(transition)?,
        })
    }
}

impl From<DeclarationKind> for pb::DeclarationKind {
    fn from(kind: DeclarationKind) -> Self {
        match kind {
            DeclarationKind::AnimationRule => Self::AnimationRule,
            DeclarationKind::SnapZone => Self::SnapZone,
            DeclarationKind::Group => Self::Group,
            DeclarationKind::Image => Self::Image,
            DeclarationKind::Ui => Self::Ui,
            DeclarationKind::Cursor => Self::Cursor,
            DeclarationKind::Effect => Self::Effect,
            DeclarationKind::Simulation => Self::Simulation,
            DeclarationKind::SimulationRule => Self::SimulationRule,
            DeclarationKind::Overview => Self::Overview,
            DeclarationKind::Shader => Self::Shader,
            DeclarationKind::Overlay => Self::Overlay,
        }
    }
}

fn declaration_kind(value: i32, field: &'static str) -> Result<DeclarationKind, WireError> {
    match pb::DeclarationKind::try_from(value) {
        Ok(pb::DeclarationKind::AnimationRule) => Ok(DeclarationKind::AnimationRule),
        Ok(pb::DeclarationKind::SnapZone) => Ok(DeclarationKind::SnapZone),
        Ok(pb::DeclarationKind::Group) => Ok(DeclarationKind::Group),
        Ok(pb::DeclarationKind::Image) => Ok(DeclarationKind::Image),
        Ok(pb::DeclarationKind::Ui) => Ok(DeclarationKind::Ui),
        Ok(pb::DeclarationKind::Cursor) => Ok(DeclarationKind::Cursor),
        Ok(pb::DeclarationKind::Effect) => Ok(DeclarationKind::Effect),
        Ok(pb::DeclarationKind::Simulation) => Ok(DeclarationKind::Simulation),
        Ok(pb::DeclarationKind::SimulationRule) => Ok(DeclarationKind::SimulationRule),
        Ok(pb::DeclarationKind::Overview) => Ok(DeclarationKind::Overview),
        Ok(pb::DeclarationKind::Shader) => Ok(DeclarationKind::Shader),
        Ok(pb::DeclarationKind::Overlay) => Ok(DeclarationKind::Overlay),
        Ok(pb::DeclarationKind::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<DeclarationRefusal> for pb::DeclarationRefusal {
    fn from(reason: DeclarationRefusal) -> Self {
        match reason {
            DeclarationRefusal::Invalid => Self::Invalid,
            DeclarationRefusal::Budget => Self::Budget,
            DeclarationRefusal::UnknownImage => Self::UnknownImage,
            DeclarationRefusal::Stale => Self::Stale,
            DeclarationRefusal::UnknownEffect => Self::UnknownEffect,
            DeclarationRefusal::UnknownShader => Self::UnknownShader,
        }
    }
}

fn declaration_refusal(value: i32, field: &'static str) -> Result<DeclarationRefusal, WireError> {
    match pb::DeclarationRefusal::try_from(value) {
        Ok(pb::DeclarationRefusal::Invalid) => Ok(DeclarationRefusal::Invalid),
        Ok(pb::DeclarationRefusal::Budget) => Ok(DeclarationRefusal::Budget),
        Ok(pb::DeclarationRefusal::UnknownImage) => Ok(DeclarationRefusal::UnknownImage),
        Ok(pb::DeclarationRefusal::Stale) => Ok(DeclarationRefusal::Stale),
        Ok(pb::DeclarationRefusal::UnknownEffect) => Ok(DeclarationRefusal::UnknownEffect),
        Ok(pb::DeclarationRefusal::UnknownShader) => Ok(DeclarationRefusal::UnknownShader),
        Ok(pb::DeclarationRefusal::Unspecified) | Err(_) => {
            Err(WireError::BadEnum { field, value })
        }
    }
}

impl From<RefusedDeclaration> for pb::RefusedDeclaration {
    fn from(
        RefusedDeclaration {
            kind,
            index,
            detail,
            reason,
            image,
            slot,
            declared_id,
            shader,
        }: RefusedDeclaration,
    ) -> Self {
        Self {
            kind: pb::DeclarationKind::from(kind) as i32,
            index,
            detail,
            reason: reason.map(|r| pb::DeclarationRefusal::from(r) as i32),
            image,
            slot: slot.map(Into::into),
            declared_id,
            shader,
        }
    }
}

impl TryFrom<pb::RefusedDeclaration> for RefusedDeclaration {
    type Error = WireError;

    fn try_from(
        pb::RefusedDeclaration {
            kind,
            index,
            detail,
            reason,
            image,
            slot,
            declared_id,
            shader,
        }: pb::RefusedDeclaration,
    ) -> Result<Self, WireError> {
        Ok(Self {
            kind: declaration_kind(kind, "RefusedDeclaration.kind")?,
            index,
            detail,
            reason: reason
                .map(|r| declaration_refusal(r, "RefusedDeclaration.reason"))
                .transpose()?,
            image,
            slot: slot.map(Into::into),
            declared_id,
            shader,
        })
    }
}
