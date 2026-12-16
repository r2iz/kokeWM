// SPDX-License-Identifier: GPL-3.0-or-later
//! Publishing the session's environment (m2-plan 3.37: `WAYLAND_DISPLAY`, `DISPLAY`,
//! `XDG_CURRENT_DESKTOP`, …) to the user's service managers, so that what they start (the
//! portals) reaches this session: `[session] import_environment`. On by default in kokeWM's
//! own session and off nested/headless, refused when explicitly requested in a nested or
//! headless session (the host's session is not kokeWM's to change), decided at the start
//! (a reload does not change it), and undone at the exit: each variable gets back the value
//! it had, or is unset. With the variables, kokeWM brings up the user's graphical session
//! (`graphical-session.target`) while its process lives: the GNOME portal's unit requires
//! it (fix 4). The exit stops the unit that holds it before it puts the variables back; the
//! target goes down once no running unit needs it.

pub(super) mod session_holder;
mod user_managers;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::time::Duration;

pub(crate) use user_managers::UserManagers;

/// The portal services that read the session at their start (m3-plan P7): the GNOME
/// backend, then the frontend.
pub(crate) const PORTAL_UNITS: [&str; 2] = [
    "xdg-desktop-portal-gnome.service",
    "xdg-desktop-portal.service",
];

use super::launch::helper_command::HelperError;

/// Where the session's environment is published: the user's service managers.
pub(crate) trait ActivationEnv {
    /// The values the variables `keys` have now, in the same order (`None`: unset).
    fn values(&mut self, keys: &[OsString]) -> Result<Vec<Option<OsString>>, ImportError>;

    /// Sets each variable to its value, or unsets it (`None`).
    fn apply(&mut self, vars: &[(OsString, Option<OsString>)]) -> Result<(), ImportError>;

    /// Stops the services `units` without waiting for them; the next request for a bus
    /// name of theirs starts them again.
    fn stop_units(&mut self, units: &[&str]) -> Result<(), ImportError>;

    /// Brings up the user's graphical session (`graphical-session.target`, which the GNOME
    /// portal's unit requires) for as long as kokeWM's process lives, and returns the unit
    /// that holds it. Stopping that unit ([`Self::stop_units`]) lets the target go down
    /// before the process ends, once no other running unit needs it.
    fn start_graphical_session(&mut self) -> Result<String, ImportError>;
}

/// Whose session kokeWM runs in.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SessionKind {
    /// Its own (the TTY).
    Own,
    /// A host compositor's (nested).
    Nested,
    /// None: offscreen outputs, for tests and capture (headless).
    Headless,
}

/// The environment could not be read or changed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImportError {
    /// A command could not be started or followed to its end.
    #[error("cannot run {program}: {source}")]
    Spawn {
        /// The command.
        program: &'static str,
        /// Why.
        #[source]
        source: HelperError,
    },
    /// A command failed.
    #[error("{program} failed ({status})")]
    Failed {
        /// The command.
        program: &'static str,
        /// How it ended.
        status: String,
    },
    /// A command did not finish in time (it was killed).
    #[error("{program} did not finish within {timeout:?}")]
    Timeout {
        /// The command.
        program: &'static str,
        /// How long it had.
        timeout: Duration,
    },
    /// The environment's listing could not be read.
    #[error("cannot read the environment: {0}")]
    Unreadable(String),
    /// kokeWM's own executable or start time, which the unit that holds the graphical
    /// session runs and watches, could not be read.
    #[error("cannot name kokeWM's process for the graphical session's unit: {0}")]
    Holder(#[source] std::io::Error),
}

/// An import that was done, to undo at the exit.
#[derive(Debug)]
pub(crate) struct Imported<A: ActivationEnv> {
    target: A,
    /// Each imported variable with the value it had before.
    earlier: Vec<(OsString, Option<OsString>)>,
    /// The unit that holds the graphical session kokeWM brought up, if it did.
    session: Option<String>,
}

/// Imports `vars` into `target` when `wanted` and the session is kokeWM's own, then brings
/// up the graphical session, and returns what to undo. A nested or headless session refuses
/// both (logged). A failed import is logged, and whatever was changed is put back as far as
/// it can be; a graphical session that cannot come up is a WARN, and the import stays.
pub(crate) fn import<A: ActivationEnv>(
    wanted: bool,
    session: SessionKind,
    vars: &[(OsString, OsString)],
    mut target: A,
) -> Option<Imported<A>> {
    if !wanted {
        return None;
    }
    match session {
        SessionKind::Own => {}
        SessionKind::Nested => {
            tracing::warn!(
                "[session] import_environment is refused in a nested session: the host's \
                 environment stays as it is"
            );
            return None;
        }
        SessionKind::Headless => {
            tracing::warn!(
                "[session] import_environment is refused in a headless session: it is not \
                 the user's"
            );
            return None;
        }
    }
    let keys: Vec<OsString> = vars.iter().map(|(key, _)| key.clone()).collect();
    let earlier = match target.values(&keys) {
        Ok(values) => keys.into_iter().zip(values).collect(),
        Err(e) => {
            tracing::warn!(%e, "not importing the environment: its values cannot be read");
            return None;
        }
    };
    let mut imported = Imported {
        target,
        earlier,
        session: None,
    };
    let set: Vec<(OsString, Option<OsString>)> = vars
        .iter()
        .map(|(key, value)| (key.clone(), Some(value.clone())))
        .collect();
    if let Err(e) = imported.target.apply(&set) {
        tracing::warn!(%e, "cannot import the environment; undoing it");
        if let Err(e) = imported.restore() {
            tracing::warn!(%e, "cannot undo a part of the environment's import");
        }
        return None;
    }
    tracing::info!(variables = vars.len(), "imported the environment");
    match imported.target.start_graphical_session() {
        Ok(unit) => {
            tracing::info!(
                unit = %unit,
                "the unit that holds graphical-session.target runs until kokeWM ends"
            );
            imported.session = Some(unit);
        }
        Err(e) => tracing::warn!(
            %e,
            "cannot bring up graphical-session.target: xdg-desktop-portal-gnome requires \
             it, so the portal cannot share the screen"
        ),
    }
    Some(imported)
}

impl<A: ActivationEnv> Imported<A> {
    /// Stops the portals ([`PORTAL_UNITS`]) for the next request to start them again in this
    /// session; a failure is a WARN.
    pub(crate) fn restart_portals(&mut self) {
        match self.target.stop_units(&PORTAL_UNITS) {
            Ok(()) => tracing::info!(
                units = ?PORTAL_UNITS,
                "the portals are stopped: the next request starts them in this session"
            ),
            Err(e) => tracing::warn!(%e, "cannot stop the portals; they keep the old session"),
        }
    }

    /// Stops the unit that holds the graphical session kokeWM brought up (without waiting; a
    /// failure is a WARN, as the unit ends with kokeWM's process anyway; the target goes
    /// down once no running unit needs it), then gives each imported variable back the
    /// value it had, or unsets it.
    pub(crate) fn restore(mut self) -> Result<(), ImportError> {
        if let Some(unit) = self.session.take() {
            match self.target.stop_units(&[&unit]) {
                Ok(()) => tracing::info!(
                    unit = %unit,
                    "the unit that holds graphical-session.target is stopping"
                ),
                Err(e) => tracing::warn!(
                    %e,
                    unit = %unit,
                    "cannot stop the unit that holds graphical-session.target; it ends with \
                     kokeWM's process"
                ),
            }
        }
        self.target.apply(&self.earlier)
    }
}
