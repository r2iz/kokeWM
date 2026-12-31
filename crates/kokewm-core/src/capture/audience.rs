// SPDX-License-Identifier: GPL-3.0-or-later
//! Who a capture is for, and from whom something is hidden (ADR-045 decision 2).

use serde::Deserialize;

/// Who gets the frames of a capture.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Audience {
    /// Who a client or a stream's consumer shows them to: a screen share, a recording, any
    /// tool that captures through a Wayland protocol.
    Share,
    /// Who asked kokeWM for a picture: its own screenshots.
    Shot,
}

/// Which captures something is hidden from: the later, the more of them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
pub(crate) enum HideFrom {
    /// Screen shares and recordings, and any tool that captures through a Wayland protocol.
    #[default]
    Shares,
    /// Every capture, including screenshots and what agents see.
    Captures,
}

impl HideFrom {
    /// Whether the captures for `audience` are among them.
    pub(crate) fn includes(self, audience: Audience) -> bool {
        match (self, audience) {
            (_, Audience::Share) | (Self::Captures, Audience::Shot) => true,
            (Self::Shares, Audience::Shot) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Audience, HideFrom};

    #[test]
    fn what_is_hidden_from_the_shares_alone_shows_in_a_screenshot() {
        assert!(HideFrom::Shares.includes(Audience::Share));
        assert!(!HideFrom::Shares.includes(Audience::Shot));
        assert!(HideFrom::Captures.includes(Audience::Share));
        assert!(HideFrom::Captures.includes(Audience::Shot));
        assert!(HideFrom::Captures > HideFrom::Shares);
    }
}
