// SPDX-License-Identifier: GPL-3.0-or-later
//! The states a decoration switches on (m6-plan 3.59, 3.60, 4.3a): a slot's space of atoms,
//! the masks of its combinations, the cases they choose, and what asks the host for a
//! rebuild instead.

use super::{UiInsets, UiSlotId, UiStyle};
use crate::contract::PolicyWindowId;

/// A slot's state space: the atoms its decoration's build read, at most 8, in the SDK's
/// order. Combination `i` is the one in which atom `j` has the value of bit `j` of `i`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct UiStateSpace {
    /// The atoms.
    pub atoms: Vec<UiAtom>,
}

/// One yes-or-no of a window's state.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiAtom {
    /// A state kokeWM knows.
    State(UiStateAtom),
    /// Whether the window's title or app id matches.
    Matcher(UiMatcher),
}

/// A state of a window kokeWM knows.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiStateAtom {
    /// The pointer is on the decoration (not its client area).
    Hovered,
    /// A button is held on the decoration.
    Pressed,
    /// The policy's window focus.
    Focused,
    /// Maximized (a window state).
    Maximized,
    /// Fullscreen (a window state; a fullscreen window draws no decoration).
    Fullscreen,
    /// A snap's result touches the left edge (a window state).
    SnappedLeft,
    /// … the right edge (a window state).
    SnappedRight,
    /// … the top edge (a window state).
    SnappedTop,
    /// … the bottom edge (a window state).
    SnappedBottom,
    /// An interactive move.
    Moving,
    /// An interactive resize.
    Resizing,
    /// An activation was not granted; no focus since.
    Urgent,
    /// The window is xwayland-satellite's.
    Xwayland,
    /// The window itself is shared: a window cast of it, or a capture session of it that is
    /// not a cursor's (never a monitor's). Version 5. kokeWM switches it and never tells the
    /// host which window: it is no window state and never a rebuild input
    /// ([`InvalidUi::CapturedRebuilt`](crate::ui::InvalidUi::CapturedRebuilt)).
    Captured,
    /// The window has a resolved app icon. kokeWM switches this atom. Version 5.
    HasIcon,
}

impl UiStateAtom {
    /// The first contract version with this atom.
    pub(crate) fn needs(self) -> u32 {
        match self {
            Self::Captured | Self::HasIcon => 5,
            _ => 3,
        }
    }

    /// Whether it is a state of the window's size and place, which its configure carries
    /// (the only atoms insets may depend on).
    pub fn is_window_state(self) -> bool {
        matches!(
            self,
            Self::Maximized
                | Self::Fullscreen
                | Self::SnappedLeft
                | Self::SnappedRight
                | Self::SnappedTop
                | Self::SnappedBottom
        )
    }
}

/// Whether a window's title or app id matches a pattern.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiMatcher {
    /// What it matches.
    pub field: UiMatchField,
    /// How.
    pub kind: UiMatchKind,
    /// At most 256 bytes; a glob knows `*` and `?` only.
    pub pattern: String,
}

/// What a matcher matches.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiMatchField {
    /// The title, cut to 512 bytes.
    Title,
    /// The app id.
    AppId,
}

/// How a matcher matches.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiMatchKind {
    /// The whole text.
    Exact,
    /// Its start.
    Prefix,
    /// A glob: `*` any characters, `?` one.
    Glob,
}

/// A set of a space's combinations: bit `i` (byte `i / 8`, bit `i % 8`, least significant
/// first) stands for combination `i`. Exactly 32 bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiMask {
    /// The bits.
    pub bits: Vec<u8>,
}

impl UiMask {
    /// The bytes of a mask.
    pub const BYTES: usize = 32;

    /// Whether it holds combination `combination` (false past its bits).
    pub fn holds(&self, combination: usize) -> bool {
        self.bits
            .get(combination / 8)
            .is_some_and(|byte| byte & (1 << (combination % 8)) != 0)
    }

    /// The mask of these combinations.
    pub fn of(combinations: impl IntoIterator<Item = usize>) -> Self {
        let mut bits = vec![0; Self::BYTES];
        for c in combinations {
            if let Some(byte) = bits.get_mut(c / 8) {
                *byte |= 1 << (c % 8);
            }
        }
        Self { bits }
    }
}

/// A style override for the combinations of a mask.
#[derive(Clone, Debug, PartialEq)]
pub struct UiCase {
    /// The combinations.
    pub when: UiMask,
    /// The fields it sets.
    pub style: UiStyle,
}

/// The insets for the combinations of a mask (on window-state atoms only).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiInsetsCase {
    /// The combinations.
    pub when: UiMask,
    /// The insets.
    pub insets: UiInsets,
}

/// What a decoration's build read that kokeWM cannot switch on: a change asks the host for
/// a rebuild ([`UiStateNotice`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct UiRebuildInputs {
    /// Atoms past the space's 8, at most 8.
    pub atoms: Vec<UiAtom>,
    /// The title's text.
    pub title: bool,
    /// The app id's text.
    pub app_id: bool,
}

/// A window's rebuild inputs ([`Event::UiState`](crate::contract::Event::UiState)), when it
/// starts to use the slot and when they change. The title and the app id travel in the
/// world; this carries the atoms.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiStateNotice {
    /// The slot.
    pub slot: UiSlotId,
    /// The window.
    pub window: PolicyWindowId,
    /// The values of the slot's `rebuild_on.atoms`, in order.
    pub atoms: Vec<bool>,
    /// The slot's declaration the window uses.
    pub revision: u32,
    /// kokeWM's number, per window and slot, that the answer names.
    pub rebuild_id: u32,
}
