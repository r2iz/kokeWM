// SPDX-License-Identifier: GPL-3.0-or-later
//! Server-side decorations (m2-plan 3.31, 4.6; m6-plan U6): whether kokeWM decorates a window
//! ([`negotiate`]), how far its frame reaches past its geometry ([`Insets`]), and what a point
//! of its decoration does as the app acts on it ([`Part`]: the roles of the decoration's tree
//! that `koke_ui` hits).
//!
//! Pure: no Smithay or Wayland types. How a decoration looks and where its parts lie is its
//! tree's (`app::ui`: the policy's, the default package's, or kokeWM's emergency frame).

mod negotiation;
mod part;
#[cfg(test)]
mod tests;

pub(crate) use negotiation::{Mode, Preference, negotiate};
pub(crate) use part::{DecorationButton, Edge, Part};

/// How far a window's frame reaches past its geometry on each side, in logical pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Insets {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
}

impl Insets {
    /// No decoration: the frame is the geometry.
    pub(crate) const NONE: Insets = Insets {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    /// The extra width and height of the frame.
    pub(crate) fn extent(&self) -> (f64, f64) {
        (self.left + self.right, self.top + self.bottom)
    }
}

impl From<koke_ui::Insets> for Insets {
    /// A tree's insets (whole logical pixels) as the window manager's frames take them.
    fn from(insets: koke_ui::Insets) -> Self {
        Self {
            left: f64::from(insets.left),
            top: f64::from(insets.top),
            right: f64::from(insets.right),
            bottom: f64::from(insets.bottom),
        }
    }
}
