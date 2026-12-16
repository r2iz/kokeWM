// SPDX-License-Identifier: GPL-3.0-or-later
//! The decoration cursor (version 3). A cursor declared with a look holds every field but its
//! brightness (whose 0 is 1.0); without a look it is forgotten and the rest is not read.

use super::super::WireError;
use super::super::pb;
use super::super::pb::{cursor_look, cursor_scope};
use super::required;
use crate::contract::{
    CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope, DeclareCursor, UiNodeRef,
};

impl From<CursorForm> for pb::CursorForm {
    fn from(form: CursorForm) -> Self {
        match form {
            CursorForm::Replace => Self::Replace,
            CursorForm::Decorate => Self::Decorate,
        }
    }
}

fn cursor_form(value: i32) -> Result<CursorForm, WireError> {
    match pb::CursorForm::try_from(value) {
        Ok(pb::CursorForm::Replace) => Ok(CursorForm::Replace),
        Ok(pb::CursorForm::Decorate) => Ok(CursorForm::Decorate),
        Ok(pb::CursorForm::Unspecified) | Err(_) => Err(WireError::BadEnum {
            field: "DeclareCursor.form",
            value,
        }),
    }
}

impl From<CursorLook> for pb::CursorLook {
    fn from(look: CursorLook) -> Self {
        let kind = match look {
            CursorLook::Image(key) => cursor_look::Kind::Image(key),
            CursorLook::Tree(root) => cursor_look::Kind::Tree((*root).into()),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::CursorLook> for CursorLook {
    type Error = WireError;

    fn try_from(pb::CursorLook { kind }: pb::CursorLook) -> Result<Self, WireError> {
        Ok(match required(kind, "CursorLook.kind")? {
            cursor_look::Kind::Image(key) => Self::Image(key),
            cursor_look::Kind::Tree(root) => Self::Tree(Box::new(root.try_into()?)),
        })
    }
}

impl From<CursorScope> for pb::CursorScope {
    fn from(scope: CursorScope) -> Self {
        let kind = match scope {
            CursorScope::Everywhere => cursor_scope::Kind::Everywhere(pb::Empty {}),
            CursorScope::Windows(windows) => cursor_scope::Kind::Windows(windows.into()),
            CursorScope::Hover(UiNodeRef { slot, node }) => {
                cursor_scope::Kind::Hover(pb::UiNodeRef {
                    slot: Some(slot.into()),
                    node: Some(node.into()),
                })
            }
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::CursorScope> for CursorScope {
    type Error = WireError;

    fn try_from(pb::CursorScope { kind }: pb::CursorScope) -> Result<Self, WireError> {
        Ok(match required(kind, "CursorScope.kind")? {
            cursor_scope::Kind::Everywhere(pb::Empty {}) => Self::Everywhere,
            cursor_scope::Kind::Windows(windows) => Self::Windows(windows.try_into()?),
            cursor_scope::Kind::Hover(pb::UiNodeRef { slot, node }) => Self::Hover(UiNodeRef {
                slot: required(slot, "UiNodeRef.slot")?.into(),
                node: required(node, "UiNodeRef.node")?.into(),
            }),
        })
    }
}

impl From<DeclareCursor> for pb::DeclareCursor {
    fn from(DeclareCursor { id, cursor }: DeclareCursor) -> Self {
        let id = Some(pb::CursorId { value: id.0 });
        match cursor {
            None => Self {
                id,
                look: None,
                hotspot: None,
                scope: None,
                form: pb::CursorForm::Unspecified as i32,
                brightness: 0.0,
                live: None,
            },
            Some(CursorDecl {
                look,
                hotspot,
                scope,
                form,
                brightness,
                live,
            }) => Self {
                id,
                look: Some(look.into()),
                hotspot: Some(hotspot.into()),
                scope: Some(scope.into()),
                form: pb::CursorForm::from(form) as i32,
                brightness,
                live: live.map(|CursorLive { buttons }| pb::CursorLive { buttons }),
            },
        }
    }
}

impl TryFrom<pb::DeclareCursor> for DeclareCursor {
    type Error = WireError;

    fn try_from(
        pb::DeclareCursor {
            id,
            look,
            hotspot,
            scope,
            form,
            brightness,
            live,
        }: pb::DeclareCursor,
    ) -> Result<Self, WireError> {
        let id = CursorId(required(id, "DeclareCursor.id")?.value);
        let Some(look) = look else {
            return Ok(Self { id, cursor: None });
        };
        Ok(Self {
            id,
            cursor: Some(CursorDecl {
                look: look.try_into()?,
                hotspot: required(hotspot, "DeclareCursor.hotspot")?.into(),
                scope: required(scope, "DeclareCursor.scope")?.try_into()?,
                form: cursor_form(form)?,
                brightness,
                live: live.map(|pb::CursorLive { buttons }| CursorLive { buttons }),
            }),
        })
    }
}
