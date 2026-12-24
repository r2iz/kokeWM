// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app asks koke-dbus to publish, and where (m3-plan 3 の 17, 3 の 47, 4.4): the
//! bus address and the faces are the app's to choose; koke-dbus never looks for a bus.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::BusAddress;

/// How long a D-Bus call waits for the compositor's answer by default: well under the
/// 25 s a GDBus caller waits (xdg-desktop-portal-gnome), well over a busy main loop's turn.
pub const DEFAULT_ANSWER_DEADLINE: Duration = Duration::from_secs(2);

/// How long a call koke-dbus makes on a bus (to the bus itself, or to logind) waits for its
/// answer by default: D-Bus's customary 25 s (libdbus's and GDBus's default).
pub const DEFAULT_CALL_DEADLINE: Duration = Duration::from_secs(25);

/// One face kokeWM publishes on the session bus: a well-known name and its object.
///
/// The variants are declared in the order their names are requested (m3-plan 4.4:
/// ScreenCast, DisplayConfig, Introspect, ServiceChannel, Screenshot, ScreenSaver; then
/// PowerManagement, judgment-log 138, RemoteDesktop and InputCapture, ADR-042); the faces of later items
/// come in at their place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Face {
    /// `org.gnome.Mutter.ScreenCast`: the screen casts, for the portal backend only (m3-plan
    /// P5).
    ScreenCast,
    /// `org.gnome.Mutter.DisplayConfig`: the monitors and their layout (m3-plan P3).
    DisplayConfig,
    /// `org.gnome.Shell.Introspect`: the windows, for the portal backend only (m3-plan P4).
    Introspect,
    /// `org.gnome.Mutter.ServiceChannel`: a Wayland connection of the portal's dialogs
    /// (m3-plan P4).
    ServiceChannel,
    /// `org.gnome.Shell.Screenshot`: screenshots, for the portal backend only (m3-plan P6a).
    Screenshot,
    /// `org.freedesktop.ScreenSaver`: programs that hold the idleness back (m3-plan P6b).
    ScreenSaver,
    /// `org.freedesktop.PowerManagement`: programs that hold the idleness back through its
    /// `Inhibit` interface, in the same holds as ScreenSaver's (judgment-log 138).
    PowerManagement,
    /// `org.gnome.Mutter.RemoteDesktop`: programs that use the keyboard and the pointer, for
    /// the portal backend only (ADR-042).
    RemoteDesktop,
    /// `org.gnome.Mutter.InputCapture`: programs that take the user's input once the pointer
    /// leaves the desktop, for the portal backend only (ADR-042).
    InputCapture,
    /// `org.freedesktop.impl.portal.GlobalShortcuts`, for the portal's frontend only
    /// (ADR-037), under the name of kokeWM's own portal backend. Published only with the
    /// compositor's shortcuts ([`crate::DbusService::start_with_shortcuts`]).
    GlobalShortcuts,
}

impl Face {
    /// Every face, in the order their names are requested.
    pub const ALL: &'static [Face] = &[
        Face::ScreenCast,
        Face::DisplayConfig,
        Face::Introspect,
        Face::ServiceChannel,
        Face::Screenshot,
        Face::ScreenSaver,
        Face::PowerManagement,
        Face::RemoteDesktop,
        Face::InputCapture,
        Face::GlobalShortcuts,
    ];

    /// The well-known name the face is published under.
    pub fn bus_name(self) -> &'static str {
        match self {
            Self::ScreenCast => "org.gnome.Mutter.ScreenCast",
            Self::DisplayConfig => "org.gnome.Mutter.DisplayConfig",
            Self::Introspect => "org.gnome.Shell.Introspect",
            Self::ServiceChannel => "org.gnome.Mutter.ServiceChannel",
            Self::Screenshot => "org.gnome.Shell.Screenshot",
            Self::ScreenSaver => "org.freedesktop.ScreenSaver",
            Self::PowerManagement => "org.freedesktop.PowerManagement",
            Self::RemoteDesktop => "org.gnome.Mutter.RemoteDesktop",
            Self::InputCapture => "org.gnome.Mutter.InputCapture",
            Self::GlobalShortcuts => "org.freedesktop.impl.portal.desktop.kokewm",
        }
    }

    /// The path of the face's object (the ScreenSaver's is also served at
    /// [`crate::mutter::SCREEN_SAVER_LEGACY_PATH`]).
    pub(crate) fn object_path(self) -> &'static str {
        match self {
            Self::ScreenCast => "/org/gnome/Mutter/ScreenCast",
            Self::DisplayConfig => "/org/gnome/Mutter/DisplayConfig",
            Self::Introspect => "/org/gnome/Shell/Introspect",
            Self::ServiceChannel => "/org/gnome/Mutter/ServiceChannel",
            Self::Screenshot => "/org/gnome/Shell/Screenshot",
            Self::ScreenSaver => "/org/freedesktop/ScreenSaver",
            Self::PowerManagement => "/org/freedesktop/PowerManagement/Inhibit",
            Self::RemoteDesktop => "/org/gnome/Mutter/RemoteDesktop",
            Self::InputCapture => "/org/gnome/Mutter/InputCapture",
            Self::GlobalShortcuts => "/org/freedesktop/portal/desktop",
        }
    }
}

/// A set of faces, iterated in the order their names are requested.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Faces(BTreeSet<Face>);

impl Faces {
    /// No face.
    pub fn none() -> Self {
        Self::default()
    }

    /// Every face kokeWM has.
    pub fn all() -> Self {
        Self(Face::ALL.iter().copied().collect())
    }

    /// These faces and `face`.
    #[must_use]
    pub fn with(mut self, face: Face) -> Self {
        self.0.insert(face);
        self
    }

    /// True if `face` is one of them.
    pub fn contains(&self, face: Face) -> bool {
        self.0.contains(&face)
    }

    /// True if there is none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The faces, in the order their names are requested.
    pub fn iter(&self) -> impl Iterator<Item = Face> + '_ {
        self.0.iter().copied()
    }

    /// Takes `face` out; false if it was not one of them.
    pub(crate) fn remove(&mut self, face: Face) -> bool {
        self.0.remove(&face)
    }
}

/// What koke-dbus does, and where: the faces it publishes on the session bus (none without
/// its address, with a WARN), whether it takes logind's delay inhibitor on the system bus
/// (likewise) and follows the lock of the app's session there, and how long a call waits for
/// the compositor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbusConfig {
    pub(crate) session: Option<BusAddress>,
    pub(crate) faces: Faces,
    pub(crate) answer_deadline: Duration,
    pub(crate) call_deadline: Duration,
    /// `Some` when logind is to be watched: the system bus's address, if there is one.
    pub(crate) logind: Option<Option<BusAddress>>,
    /// Whether the lock of the app's session is followed on the same logind.
    pub(crate) session_lock: bool,
}

impl DbusConfig {
    /// Publishes `faces` on the session bus at `session`, with the
    /// [`DEFAULT_ANSWER_DEADLINE`]; logind is not watched.
    pub fn new(session: Option<BusAddress>, faces: Faces) -> Self {
        Self {
            session,
            faces,
            answer_deadline: DEFAULT_ANSWER_DEADLINE,
            call_deadline: DEFAULT_CALL_DEADLINE,
            logind: None,
            session_lock: false,
        }
    }

    /// The same, also holding logind's delay inhibitor of sleep on the system bus at `system`
    /// and telling the app of each sleep ([`logind`](crate::logind)). Without an address, no
    /// inhibitor is taken (a WARN).
    #[must_use]
    pub fn with_logind(mut self, system: Option<BusAddress>) -> Self {
        self.logind = Some(system);
        self
    }

    /// The same, also following the lock of the logind session the app runs in, where logind
    /// is watched ([`Self::with_logind`]): its `Lock` and `Unlock` signals are told as
    /// [`DbusEvent`](crate::DbusEvent)s, and [`DbusService::set_locked_hint`] tells it whether
    /// the session is locked.
    ///
    /// [`DbusService::set_locked_hint`]: crate::DbusService::set_locked_hint
    #[must_use]
    pub fn with_session_lock(mut self) -> Self {
        self.session_lock = true;
        self
    }

    /// The same, with calls waiting at most `deadline` for the compositor's answers.
    #[must_use]
    pub fn with_answer_deadline(mut self, deadline: Duration) -> Self {
        self.answer_deadline = deadline;
        self
    }

    /// The same, with koke-dbus's own calls on a bus waiting at most `deadline` for their
    /// answers (a timed-out call is a WARN, as if it had failed).
    #[must_use]
    pub fn with_call_deadline(mut self, deadline: Duration) -> Self {
        self.call_deadline = deadline;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_faces_go_in_the_order_of_their_names() {
        let order: Vec<Face> = Faces::all().iter().collect();
        assert_eq!(order, Face::ALL);
        assert!(Faces::none().is_empty());
        assert!(
            Faces::none()
                .with(Face::DisplayConfig)
                .contains(Face::DisplayConfig)
        );
    }

    /// The names and paths are the Mutter ones that xdg-desktop-portal-gnome 50 asks for
    /// (docs/research/evidence/m3-x5/README.md, 1), then the freedesktop ones programs call
    /// to hold the idleness back (Firefox's libxul names PowerManagement's: judgment-log 138),
    /// then the one `kokewm.portal` gives xdg-desktop-portal (ADR-037).
    #[test]
    fn each_face_has_its_mutter_name_and_path() {
        let named: Vec<(&str, &str)> = Face::ALL
            .iter()
            .map(|face| (face.bus_name(), face.object_path()))
            .collect();
        assert_eq!(
            named,
            [
                (
                    "org.gnome.Mutter.ScreenCast",
                    "/org/gnome/Mutter/ScreenCast"
                ),
                (
                    "org.gnome.Mutter.DisplayConfig",
                    "/org/gnome/Mutter/DisplayConfig"
                ),
                ("org.gnome.Shell.Introspect", "/org/gnome/Shell/Introspect"),
                (
                    "org.gnome.Mutter.ServiceChannel",
                    "/org/gnome/Mutter/ServiceChannel"
                ),
                ("org.gnome.Shell.Screenshot", "/org/gnome/Shell/Screenshot"),
                (
                    "org.freedesktop.ScreenSaver",
                    "/org/freedesktop/ScreenSaver"
                ),
                (
                    "org.freedesktop.PowerManagement",
                    "/org/freedesktop/PowerManagement/Inhibit"
                ),
                (
                    "org.gnome.Mutter.RemoteDesktop",
                    "/org/gnome/Mutter/RemoteDesktop"
                ),
                (
                    "org.gnome.Mutter.InputCapture",
                    "/org/gnome/Mutter/InputCapture"
                ),
                (
                    "org.freedesktop.impl.portal.desktop.kokewm",
                    "/org/freedesktop/portal/desktop"
                ),
            ]
        );
    }
}
