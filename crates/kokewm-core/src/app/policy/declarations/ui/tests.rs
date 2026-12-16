// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: J-7230: the UI commands that fill a node with a shader the connection never declared
//! (UNKNOWN_SHADER) or of another kind (INVALID) are refused and left out of the batch.

use koke_policy::contract::ui::{
    UiDeclare, UiDecoration, UiFill, UiInsert, UiNode, UiNodeId, UiOp, UiPatch, UiShaderFill,
    UiSlotId, UiSlotKind, UiStyle,
};
use koke_policy::contract::{DeclarationKind, DeclarationRefusal, PolicyWindowId, ShaderKind};
use koke_policy::ui::UiChange;

use super::fills_known;
use crate::app::policy::declarations::effects::KnownShaders;

struct Known;

impl KnownShaders for Known {
    fn kind_of(&self, key: &[u8]) -> Option<ShaderKind> {
        match key.first() {
            Some(1) => Some(ShaderKind::UiFill),
            Some(2) => Some(ShaderKind::WindowPlane),
            _ => None,
        }
    }
}

fn filled(key: u8) -> UiNode {
    UiNode {
        hover: Some(UiStyle {
            fill: Some(UiFill::Shader(UiShaderFill {
                key: vec![key; 32],
                params: Vec::new(),
                animated: false,
            })),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(5))
    }
}

fn declare(index: u32, key: u8) -> UiChange {
    let mut root = UiNode::new(UiNodeId(1));
    root.children.push(filled(key));
    UiChange::Declare {
        index,
        declare: Box::new(UiDeclare {
            slot: UiSlotId(index),
            kind: Some(UiSlotKind::Decoration(UiDecoration {
                window_match: None,
                insets: None,
                root,
                space: None,
                insets_cases: Vec::new(),
                default_package: false,
                rebuild_on: None,
            })),
            revision: 1,
        }),
    }
}

fn patch(index: u32, key: u8, window: Option<PolicyWindowId>) -> UiChange {
    UiChange::Patch {
        index,
        patch: UiPatch {
            slot: UiSlotId(9),
            ops: vec![UiOp::Insert(UiInsert {
                parent: UiNodeId(1),
                index: 0,
                node: filled(key),
            })],
            window,
            revision: 1,
            rebuild_id: None,
        },
    }
}

fn indices(changes: &[UiChange]) -> Vec<Option<u32>> {
    changes
        .iter()
        .map(|c| match c {
            UiChange::Reset => None,
            UiChange::Declare { index, .. } | UiChange::Patch { index, .. } => Some(*index),
        })
        .collect()
}

/// A declaration and a slot's patch that fill with a declared UI fill key are kept; a key
/// never declared is refused UNKNOWN_SHADER (the key named), a window effect's key INVALID;
/// the refused commands are left out, the rest kept in their order.
#[test]
fn unknown_and_other_kinds_of_fill_keys_are_refused() {
    let changes = vec![
        UiChange::Reset,
        declare(1, 1),
        declare(2, 3),
        declare(3, 2),
        patch(4, 1, None),
        patch(5, 3, None),
    ];
    let (kept, refused) = fills_known(&changes, &Known);
    assert_eq!(indices(&kept), [None, Some(1), Some(4)]);
    let told: Vec<_> = refused
        .iter()
        .map(|r| (r.index, r.kind, r.reason, r.shader.first().copied(), r.slot))
        .collect();
    assert_eq!(
        told,
        [
            (
                2,
                DeclarationKind::Ui,
                Some(DeclarationRefusal::UnknownShader),
                Some(3),
                Some(UiSlotId(2))
            ),
            (
                3,
                DeclarationKind::Ui,
                Some(DeclarationRefusal::Invalid),
                None,
                Some(UiSlotId(3))
            ),
            (
                5,
                DeclarationKind::Ui,
                Some(DeclarationRefusal::UnknownShader),
                Some(3),
                Some(UiSlotId(9))
            ),
        ]
    );
}

/// A window's patch is koke-policy's to drop or answer: kept here, whatever its keys.
#[test]
fn a_windows_patch_is_kept() {
    let changes = vec![patch(
        1,
        3,
        Some(PolicyWindowId {
            index: 4,
            generation: 1,
        }),
    )];
    let (kept, refused) = fills_known(&changes, &Known);
    assert_eq!(kept, changes);
    assert!(refused.is_empty());
}
