// SPDX-License-Identifier: GPL-3.0-or-later
//! `[bell]`: what a program's bell does (xdg-system-bell).

/// `[bell]`: what a program's bell does (xdg-system-bell). kokeWM makes no sound of its own.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub(crate) struct BellConfig {
    /// `visual` (default true): flash the frame of the window that rings, or the edge of the
    /// output under the pointer for a program that names no window.
    pub(crate) visual: bool,
    /// `command` (default none): a program started at a ring, with its arguments (no shell):
    /// a player of a sound, say. A ring while the last one still runs starts none.
    #[cfg_attr(test, schemars(length(min = 1)))]
    pub(crate) command: Option<Vec<String>>,
}

impl Default for BellConfig {
    fn default() -> Self {
        Self {
            visual: true,
            command: None,
        }
    }
}
