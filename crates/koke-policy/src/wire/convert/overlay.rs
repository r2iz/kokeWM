// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's messages and the overlays (version 8). An overlay with a tree says where it lies;
//! without a tree it goes and the rest is not read.

use super::super::WireError;
use super::super::pb;
use super::required;
use crate::contract::ui::UiVec2;
use crate::contract::{Overlay, OverlayAnchor, OverlayId, PolicyMessage, ShowOverlay};

impl From<PolicyMessage> for pb::PolicyMessage {
    fn from(PolicyMessage { name, body }: PolicyMessage) -> Self {
        Self { name, body }
    }
}

impl From<pb::PolicyMessage> for PolicyMessage {
    fn from(pb::PolicyMessage { name, body }: pb::PolicyMessage) -> Self {
        Self { name, body }
    }
}

impl From<OverlayAnchor> for pb::OverlayAnchor {
    fn from(anchor: OverlayAnchor) -> Self {
        match anchor {
            OverlayAnchor::Center => Self::Center,
            OverlayAnchor::Top => Self::Top,
            OverlayAnchor::Bottom => Self::Bottom,
            OverlayAnchor::Left => Self::Left,
            OverlayAnchor::Right => Self::Right,
            OverlayAnchor::TopLeft => Self::TopLeft,
            OverlayAnchor::TopRight => Self::TopRight,
            OverlayAnchor::BottomLeft => Self::BottomLeft,
            OverlayAnchor::BottomRight => Self::BottomRight,
        }
    }
}

fn overlay_anchor(value: i32) -> Result<OverlayAnchor, WireError> {
    match pb::OverlayAnchor::try_from(value) {
        Ok(pb::OverlayAnchor::Center) => Ok(OverlayAnchor::Center),
        Ok(pb::OverlayAnchor::Top) => Ok(OverlayAnchor::Top),
        Ok(pb::OverlayAnchor::Bottom) => Ok(OverlayAnchor::Bottom),
        Ok(pb::OverlayAnchor::Left) => Ok(OverlayAnchor::Left),
        Ok(pb::OverlayAnchor::Right) => Ok(OverlayAnchor::Right),
        Ok(pb::OverlayAnchor::TopLeft) => Ok(OverlayAnchor::TopLeft),
        Ok(pb::OverlayAnchor::TopRight) => Ok(OverlayAnchor::TopRight),
        Ok(pb::OverlayAnchor::BottomLeft) => Ok(OverlayAnchor::BottomLeft),
        Ok(pb::OverlayAnchor::BottomRight) => Ok(OverlayAnchor::BottomRight),
        Ok(pb::OverlayAnchor::Unspecified) | Err(_) => Err(WireError::BadEnum {
            field: "ShowOverlay.anchor",
            value,
        }),
    }
}

impl From<ShowOverlay> for pb::ShowOverlay {
    fn from(ShowOverlay { id, overlay }: ShowOverlay) -> Self {
        let id = Some(pb::OverlayId { value: id.0 });
        match overlay {
            None => Self {
                id,
                tree: None,
                output: None,
                anchor: pb::OverlayAnchor::Unspecified as i32,
                margin: None,
                duration_ms: 0,
            },
            Some(Overlay {
                tree,
                output,
                anchor,
                margin,
                duration_ms,
            }) => Self {
                id,
                tree: Some(tree.into()),
                output: output.map(Into::into),
                anchor: pb::OverlayAnchor::from(anchor) as i32,
                margin: Some(margin.into()),
                duration_ms,
            },
        }
    }
}

impl TryFrom<pb::ShowOverlay> for ShowOverlay {
    type Error = WireError;

    fn try_from(
        pb::ShowOverlay {
            id,
            tree,
            output,
            anchor,
            margin,
            duration_ms,
        }: pb::ShowOverlay,
    ) -> Result<Self, WireError> {
        let id = OverlayId(required(id, "ShowOverlay.id")?.value);
        let Some(tree) = tree else {
            return Ok(Self { id, overlay: None });
        };
        Ok(Self {
            id,
            overlay: Some(Overlay {
                tree: tree.try_into()?,
                output: output.map(Into::into),
                anchor: overlay_anchor(anchor)?,
                margin: margin.map_or(UiVec2 { x: 0.0, y: 0.0 }, Into::into),
                duration_ms,
            }),
        })
    }
}
