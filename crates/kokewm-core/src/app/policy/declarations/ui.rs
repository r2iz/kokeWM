// SPDX-License-Identifier: GPL-3.0-or-later
//! The shaders the policy's UI commands fill nodes with (version 4; G6, J-7230): before
//! koke-policy applies a batch's UI commands (`koke_policy::ui`), a `UiDeclare` or a slot's
//! `UiPatch` that fills a node with a shader the connection never declared is refused
//! (`UNKNOWN_SHADER`, the key) and one whose key is of another kind (a window effect's) is
//! refused as `INVALID`; either is left out of the batch, so the slot keeps what it had (as a
//! refusal of koke-policy's does). A shader being checked or refused is known: its fill draws
//! the fallback (transparent) until it is ready. A window's patch is not refused here (its
//! answer to a rebuild notice stays koke-policy's): an unknown key there draws the fallback.
//! A cursor's tree is not checked: a cursor draws a shader fill as its fallback (J-7149).

use koke_policy::contract::ui::{UiDecoration, UiFill, UiNode, UiOp, UiSlotKind, UiStyle};
use koke_policy::contract::{DeclarationKind, DeclarationRefusal, RefusedDeclaration, ShaderKind};
use koke_policy::ui::UiChange;

use super::effects::KnownShaders;

/// `changes` without the commands whose shader fills `shaders` refuses, and the refusals.
pub(crate) fn fills_known(
    changes: &[UiChange],
    shaders: &dyn KnownShaders,
) -> (Vec<UiChange>, Vec<RefusedDeclaration>) {
    let mut kept = Vec::with_capacity(changes.len());
    let mut refused = Vec::new();
    for change in changes {
        let (index, slot, keys) = match change {
            UiChange::Declare { index, declare } => {
                let mut keys = Vec::new();
                if let Some(UiSlotKind::Decoration(decoration)) = &declare.kind {
                    node_keys(&decoration.root, &mut keys);
                }
                (*index, declare.slot, keys)
            }
            UiChange::Patch { index, patch } if patch.window.is_none() => {
                let mut keys = Vec::new();
                for op in &patch.ops {
                    op_keys(op, &mut keys);
                }
                (*index, patch.slot, keys)
            }
            UiChange::Reset | UiChange::Patch { .. } => {
                kept.push(change.clone());
                continue;
            }
        };
        let why = keys.iter().find_map(|key| match shaders.kind_of(key) {
            None => Some((
                DeclarationRefusal::UnknownShader,
                "it fills a node with a shader not declared on this connection",
                key.clone(),
            )),
            Some(ShaderKind::UiFill) => None,
            Some(ShaderKind::WindowPlane | ShaderKind::WindowMesh) => Some((
                DeclarationRefusal::Invalid,
                "it fills a node with a window effect's shader, not a UI fill's",
                Vec::new(),
            )),
        });
        match why {
            None => kept.push(change.clone()),
            Some((reason, detail, shader)) => refused.push(RefusedDeclaration {
                kind: DeclarationKind::Ui,
                index,
                detail: detail.to_owned(),
                reason: Some(reason),
                image: Vec::new(),
                slot: Some(slot),
                declared_id: None,
                shader,
            }),
        }
    }
    (kept, refused)
}

/// The keys of the shaders that fill `decoration`'s nodes (the copy keeps their shaders:
/// CX3-4).
pub(crate) fn fill_keys(decoration: &UiDecoration) -> Vec<Vec<u8>> {
    let mut keys = Vec::new();
    node_keys(&decoration.root, &mut keys);
    keys
}

/// The keys of the shaders that fill `node` and the nodes under it, in their styles and cases.
fn node_keys(node: &UiNode, keys: &mut Vec<Vec<u8>>) {
    let styles = [&node.style, &node.hover, &node.pressed]
        .into_iter()
        .flatten()
        .chain(node.cases.iter().map(|c| &c.style));
    for style in styles {
        style_keys(style, keys);
    }
    for child in &node.children {
        node_keys(child, keys);
    }
}

fn style_keys(style: &UiStyle, keys: &mut Vec<Vec<u8>>) {
    if let Some(UiFill::Shader(fill)) = &style.fill {
        keys.push(fill.key.clone());
    }
}

/// The keys of the shaders a patch's `op` fills nodes with.
fn op_keys(op: &UiOp, keys: &mut Vec<Vec<u8>>) {
    match op {
        UiOp::Replace(node) | UiOp::UpdateNode(node) => node_keys(node, keys),
        UiOp::Insert(insert) => node_keys(&insert.node, keys),
        UiOp::SetStyle(set) => {
            if let Some(style) = &set.style {
                style_keys(style, keys);
            }
        }
        UiOp::Remove(_) | UiOp::SetText(_) | UiOp::SetInsets(_) | UiOp::SetMotion(_) => {}
    }
}

#[cfg(test)]
mod tests;
