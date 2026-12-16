// SPDX-License-Identifier: GPL-3.0-or-later
//! The decoration cursor (version 3; m6-plan 4.8, 12.27; m6-stage3-freeze 1.4, 1.5): a cursor
//! of the policy's, which kokeWM draws instead of the plain cursor or behind and around it.

use super::ui::{UiNode, UiNodeId};
use super::{Point, UiSlotId, WindowMatch};

/// A cursor of the policy's: its own number, which it declares again to replace the cursor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CursorId(pub u32);

/// What a cursor of the policy looks like.
#[derive(Clone, Debug, PartialEq)]
pub enum CursorLook {
    /// The key of an image the host declared ([`DeclareImage`](super::DeclareImage)).
    Image(Vec<u8>),
    /// A small UI tree (no client area, no role, no resize edges), drawn once a scale when it
    /// is declared.
    Tree(Box<UiNode>),
}

/// A node of a slot's tree, as the policy declared it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiNodeRef {
    /// The slot.
    pub slot: UiSlotId,
    /// The node of its tree.
    pub node: UiNodeId,
}

/// Where a cursor applies. Where several do: a node's hover over a window's over everywhere.
#[derive(Clone, Debug, PartialEq)]
pub enum CursorScope {
    /// Everywhere.
    Everywhere,
    /// Over the windows this matches.
    Windows(WindowMatch),
    /// While the pointer is over this node of a decoration.
    Hover(UiNodeRef),
}

/// How a cursor of the policy goes with the plain cursor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CursorForm {
    /// Instead of the plain cursor.
    Replace,
    /// Behind and around the plain cursor (which stays on the cursor plane where it is on one).
    Decorate,
}

/// What a declared cursor is: its look, where it applies and how it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct CursorDecl {
    /// What it looks like.
    pub look: CursorLook,
    /// In the look's logical pixels; for [`CursorForm::Decorate`], from the plain cursor's
    /// hotspot.
    pub hotspot: Point,
    /// Where it applies.
    pub scope: CursorScope,
    /// How it goes with the plain cursor.
    pub form: CursorForm,
    /// A factor on the look's (SDR) colors on an HDR output: 0 is 1.0; up to 8.
    pub brightness: f64,
    /// The tree look plays its motion against the pointer and the buttons held anywhere;
    /// `None`: drawn once a scale at rest (version 3's reading). Version 5.
    pub live: Option<CursorLive>,
}

/// A live cursor's buttons (version 5; m8-stage5-freeze 1.2, 1.4): while one of them is held
/// anywhere, every node of its tree is pressed. kokeWM plays its tree against the input, and
/// each output draws it as it is at the frame's time, its picture rasterized off kokeWM's loop
/// and shown from a later frame (m8-plan 3.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CursorLive {
    /// A set of bits: 0 `BTN_LEFT`, 1 `BTN_RIGHT`, 2 `BTN_MIDDLE`, 3 `BTN_SIDE`, 4
    /// `BTN_EXTRA`; 0: all of them.
    pub buttons: u32,
}

/// A cursor of the policy, drawn by kokeWM: a declaration, checked after its batch
/// ([`crate::cursor`]). The same id declared again replaces it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclareCursor {
    /// The cursor.
    pub id: CursorId,
    /// What it is; `None`: it is forgotten.
    pub cursor: Option<CursorDecl>,
}

impl DeclareCursor {
    /// The version of the contract it needs: 5 when it is live or its tree has a part of
    /// version 5, 4 when its tree fills a node by a shader
    /// ([`UiFill::Shader`](super::ui::UiFill::Shader)), else 3 ([`UiNode::needs`]).
    pub fn version(&self) -> u32 {
        match &self.cursor {
            Some(CursorDecl { live: Some(_), .. }) => 5,
            Some(CursorDecl {
                look: CursorLook::Tree(root),
                ..
            }) => root.needs(),
            _ => 3,
        }
    }
}
