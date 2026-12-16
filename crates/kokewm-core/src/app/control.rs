// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app asks of its backend (m2-plan 3.20): switch the VT, configure the outputs,
//! power them, set their color, and end the session. Bindings, IPC and the policy reach
//! the backend through this only; the loop carries the actions out after the dispatch, never
//! inside a Wayland request or a keyboard filter.

use std::error::Error;

use crate::output::configure::{ConfigureError, DesiredColor, HeadId, KmsStep, Power};

/// Whether a configuration is only checked or carried out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConfigureMode {
    /// Checks it without touching the display.
    Test,
    /// Carries it out.
    Apply,
}

/// A backend action that did not happen.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ControlError {
    /// The backend has no such action (the nested backend has no VT, say), or not yet.
    #[error("the backend cannot do this")]
    Unsupported,
    #[error(transparent)]
    Configure(#[from] ConfigureError),
    /// The backend tried and failed (the seat refused the VT switch, say).
    #[error("the backend refused: {0}")]
    Refused(#[source] Box<dyn Error + Send + Sync>),
}

/// The actions of a backend that the app may ask for.
pub(crate) trait BackendControl {
    /// Shows VT `vt`; the session pauses once it is shown.
    fn switch_vt(&mut self, vt: u32) -> Result<(), ControlError>;

    /// Checks or carries out `kms` (see `OutputConfigurator`).
    fn configure_outputs(
        &mut self,
        mode: ConfigureMode,
        kms: &[KmsStep],
    ) -> Result<(), ControlError>;

    /// Powers `head` on or off, keeping its configuration.
    fn set_power(&mut self, head: HeadId, power: Power) -> Result<(), ControlError>;

    /// Drives `head` with `color`.
    fn set_color(&mut self, head: HeadId, color: DesiredColor) -> Result<(), ControlError>;

    /// Ends the session at the end of this loop iteration, as a requested stop.
    fn request_exit(&mut self);
}
