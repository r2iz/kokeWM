// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer on one window's decoration (m6-plan 3.32, 3.34, 4.3a the roles and the
//! atoms; ADR-031 decisions 10, 30, 44): the nodes it is on, the button held and the
//! declaration it was pressed on, and what a press and a release do.
//!
//! | Input | Does |
//! |---|---|
//! | motion | the nodes on the way from the topmost node under the pointer to the root are hovered (none over the client area); the decoration is `hovered` while any is |
//! | press (none held) | the nodes under the pointer are pressed, the decoration `pressed`; with the left button a resize band starts a resize, a `Move` or `Title` role a move ([`Drag`]) |
//! | release (of the button held) | a click when the topmost node under the pointer is the pressed one: the left button's on a `Close`, `Maximize` or `Minimize` role works it ([`Clicked::Button`]); the left, right or middle button's on a `Custom` role goes to the policy with the declaration it was pressed on ([`Clicked::Custom`], m6-plan E2-2) |
//! | another button while one is held | nothing |
//!
//! Roles are found as `koke-ui` hits them: the nearest role on the way to the root (a
//! resize band only within its band). The point is in the decoration's logical px and is hit
//! against the revision the hit path reads (`UiSceneRevision::hits`), as the seat hits it
//! ([`HitPoint`]): where the window's drawn client leaves the point out although the tree's
//! client area has it (a corner cut while its radius springs), what is behind the client area
//! there (`HitTable::cutout_at`; W8 B5, ADR-031 decision 10's note).

use koke_policy::contract::UiSlotId;
use koke_ui::{Action, Edges, Hit, HitTable, NodeId, PointerState, Role, UiPoint};

use crate::decor::DecorationButton;

/// `BTN_LEFT`: the button that works the roles.
pub(crate) const BTN_LEFT: u32 = 0x110;
/// The buttons a `Custom` role's click is told for (`BTN_LEFT`, `BTN_RIGHT`, `BTN_MIDDLE`).
pub(crate) const CUSTOM_BUTTONS: [u32; 3] = [0x110, 0x111, 0x112];

/// A point of a decoration as the seat hits it (in its logical px): where `client_cut`, the
/// window's drawn client leaves it out although the tree's client area has it, and it hits
/// what is behind the client area there (`HitTable::cutout_at`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct HitPoint {
    pub(crate) at: UiPoint,
    pub(crate) client_cut: bool,
}

impl HitPoint {
    /// What the point is on, if anything of the decoration.
    pub(crate) fn hit(self, hits: &HitTable) -> Option<Hit> {
        if self.client_cut {
            hits.cutout_at(self.at)
        } else {
            hits.at(self.at)
        }
    }

    /// The nodes the point is on, root first (none on the client area).
    pub(crate) fn hovered(self, hits: &HitTable) -> Vec<NodeId> {
        if self.client_cut {
            hits.cutout_hovered_at(self.at)
        } else {
            hits.hovered_at(self.at)
        }
    }
}

/// A point no clip cuts the client at.
impl From<UiPoint> for HitPoint {
    fn from(at: UiPoint) -> Self {
        Self {
            at,
            client_cut: false,
        }
    }
}

/// The policy's declaration a decoration was drawn from: its slot and the host's revision of
/// it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Declared {
    /// The slot.
    pub(crate) slot: UiSlotId,
    /// The revision of its declaration.
    pub(crate) revision: u32,
}

/// What a press starts at once: an interactive move or resize.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Drag {
    /// A move (a `Move` or `Title` role).
    Move,
    /// A resize of these edges (a resize band).
    Resize(Edges),
}

/// A click on a `Custom` role, as the policy is told of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CustomClick {
    /// The declaration the node was pressed on (its slot, and the revision then).
    pub(crate) declared: Declared,
    /// The node.
    pub(crate) node: NodeId,
    /// The button.
    pub(crate) button: u32,
}

/// What a release does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Clicked {
    /// Works a title bar button's role.
    Button(DecorationButton),
    /// Goes to the policy.
    Custom(CustomClick),
}

#[derive(Clone, Debug, PartialEq)]
struct Press {
    node: NodeId,
    action: Action,
    button: u32,
    declared: Option<Declared>,
    path: Vec<NodeId>,
}

/// The pointer on one decoration (the table of [`self`](crate::app::ui::pointer)).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DecorationPointer {
    hovered: Vec<NodeId>,
    press: Option<Press>,
}

impl DecorationPointer {
    /// The pointer is at `at` (none: off the decoration); whether the nodes it is on
    /// changed.
    pub(crate) fn moved(&mut self, hits: &HitTable, at: Option<HitPoint>) -> bool {
        let hovered = at.map(|p| p.hovered(hits)).unwrap_or_default();
        if hovered == self.hovered {
            return false;
        }
        self.hovered = hovered;
        true
    }

    /// `button` went down at `at` on a decoration drawn from `declared` (none: kokeWM's
    /// own); the drag it starts, if any. Nothing while another button is held.
    pub(crate) fn press(
        &mut self,
        hits: &HitTable,
        at: HitPoint,
        button: u32,
        declared: Option<Declared>,
    ) -> Option<Drag> {
        if self.press.is_some() {
            return None;
        }
        let Some(Hit::Decoration { node, action }) = at.hit(hits) else {
            return None;
        };
        self.press = Some(Press {
            node,
            action,
            button,
            declared,
            path: at.hovered(hits),
        });
        if button != BTN_LEFT {
            return None;
        }
        match action {
            Action::Resize { edges, .. } => Some(Drag::Resize(edges)),
            Action::Role {
                role: Role::Move | Role::Title,
                ..
            } => Some(Drag::Move),
            _ => None,
        }
    }

    /// `button` went up at `at` (none: off the decoration); the click it makes, if any.
    pub(crate) fn release(
        &mut self,
        hits: &HitTable,
        at: Option<HitPoint>,
        button: u32,
    ) -> Option<Clicked> {
        if self.press.as_ref().is_none_or(|p| p.button != button) {
            return None;
        }
        let press = self.press.take()?;
        let on = at.and_then(|p| p.hit(hits));
        if !matches!(on, Some(Hit::Decoration { node, .. }) if node == press.node) {
            return None;
        }
        let Action::Role { role, node } = press.action else {
            return None;
        };
        match role {
            Role::Close | Role::Maximize | Role::Minimize if button == BTN_LEFT => {
                Some(Clicked::Button(match role {
                    Role::Close => DecorationButton::Close,
                    Role::Maximize => DecorationButton::Maximize,
                    _ => DecorationButton::Minimize,
                }))
            }
            Role::Custom if CUSTOM_BUTTONS.contains(&button) => press.declared.map(|declared| {
                Clicked::Custom(CustomClick {
                    declared,
                    node,
                    button,
                })
            }),
            _ => None,
        }
    }

    /// The pointer left the window, or its decoration went: nothing is hovered or held.
    /// Whether anything was.
    pub(crate) fn clear(&mut self) -> bool {
        let was = !self.hovered.is_empty() || self.press.is_some();
        *self = Self::default();
        was
    }

    /// Whether the decoration is hovered (the `hovered` atom).
    pub(crate) fn hovered(&self) -> bool {
        !self.hovered.is_empty()
    }

    /// Whether a button is held on the decoration (the `pressed` atom).
    pub(crate) fn pressed(&self) -> bool {
        self.press.is_some()
    }

    /// The nodes hovered and pressed, as a selection reads them.
    pub(crate) fn state(&self) -> PointerState {
        PointerState {
            hovered: self.hovered.clone(),
            pressed: self
                .press
                .as_ref()
                .map(|p| p.path.clone())
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests;
