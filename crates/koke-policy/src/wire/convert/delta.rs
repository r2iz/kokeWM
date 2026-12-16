// SPDX-License-Identifier: GPL-3.0-or-later
//! The world as a change (version 2): a part that did not change is an absent wrapper.

use super::super::WireError;
use super::super::pb;
use super::{each, owner_kind};
use crate::contract::WorldDelta;

impl From<WorldDelta> for pb::WorldDelta {
    fn from(
        WorldDelta {
            serial,
            base,
            windows,
            removed,
            outputs,
            stack,
            window_focus,
            keyboard_owner,
            groups,
        }: WorldDelta,
    ) -> Self {
        Self {
            serial,
            base,
            windows: windows.into_iter().map(Into::into).collect(),
            removed: removed.into_iter().map(Into::into).collect(),
            outputs: outputs.map(|outputs| pb::OutputsUpdate {
                outputs: outputs.into_iter().map(Into::into).collect(),
            }),
            stack: stack.map(|stack| pb::StackUpdate {
                stack: stack.into_iter().map(Into::into).collect(),
            }),
            window_focus: window_focus.map(|focus| pb::FocusUpdate {
                window_focus: focus.map(Into::into),
            }),
            keyboard_owner: keyboard_owner.map(|kind| pb::KeyboardOwnerUpdate {
                kind: pb::OwnerKind::from(kind) as i32,
            }),
            groups: groups.map(|groups| pb::GroupsUpdate {
                groups: groups.into_iter().map(Into::into).collect(),
            }),
        }
    }
}

impl TryFrom<pb::WorldDelta> for WorldDelta {
    type Error = WireError;

    fn try_from(
        pb::WorldDelta {
            serial,
            base,
            windows,
            removed,
            outputs,
            stack,
            window_focus,
            keyboard_owner,
            groups,
        }: pb::WorldDelta,
    ) -> Result<Self, WireError> {
        Ok(Self {
            serial,
            base,
            windows: each(windows)?,
            removed: removed.into_iter().map(Into::into).collect(),
            outputs: outputs
                .map(|pb::OutputsUpdate { outputs }| each(outputs))
                .transpose()?,
            stack: stack
                .map(|pb::StackUpdate { stack }| stack.into_iter().map(Into::into).collect()),
            window_focus: window_focus
                .map(|pb::FocusUpdate { window_focus }| window_focus.map(Into::into)),
            keyboard_owner: keyboard_owner
                .map(|pb::KeyboardOwnerUpdate { kind }| {
                    owner_kind(kind, "KeyboardOwnerUpdate.kind")
                })
                .transpose()?,
            groups: groups
                .map(|pb::GroupsUpdate { groups }| each(groups))
                .transpose()?,
        })
    }
}
