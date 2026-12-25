// SPDX-License-Identifier: GPL-3.0-or-later
//! Publishing the faces (m3-plan 3 の 17, 4.4): in the order of their names, each face's
//! object is served, then its name requested with DO_NOT_QUEUE. A name another process owns
//! (or one that cannot be requested) drops that face alone, with a WARN and
//! [`DbusEvent::NameLost`]. One INFO line then names the faces published and their names
//! (judgment-log 138), and [`DbusEvent::Ready`] follows.

use std::fmt::Display;

use crate::{DbusEvent, Face, Faces};

/// The bus side of publishing a face.
pub(crate) trait FaceHost {
    /// What the bus reported.
    type Error: Display;

    /// Serves `face`'s object (before its name is taken, so that no call to the name finds
    /// no object).
    async fn serve(&self, face: Face) -> Result<(), Self::Error>;

    /// Requests `face`'s name without queueing: true if it is ours now, false if another
    /// process owns it.
    async fn request_name(&self, face: Face) -> Result<bool, Self::Error>;

    /// Stops serving `face`'s object.
    async fn withdraw(&self, face: Face);
}

/// Publishes `faces` on `host` and returns those that are published; `events` hears of
/// each face that is not, then of the end ([`DbusEvent::Ready`]).
pub(crate) async fn publish(
    host: &impl FaceHost,
    faces: &Faces,
    events: &dyn Fn(DbusEvent),
) -> Faces {
    let mut published = faces.clone();
    for face in faces.iter() {
        let name = face.bus_name();
        let taken = match host.serve(face).await {
            Ok(()) => host.request_name(face).await,
            Err(e) => Err(e),
        };
        match taken {
            Ok(true) => continue,
            Ok(false) => {
                tracing::warn!(
                    name,
                    "another process owns the name; its face is not published"
                );
            }
            Err(e) => tracing::warn!(name, %e, "cannot publish the face"),
        }
        host.withdraw(face).await;
        published.remove(face);
        events(DbusEvent::NameLost(name));
    }
    // Strings, which kokewm's log format quotes: the lists hold spaces.
    let faces = published
        .iter()
        .map(|face| format!("{face:?}"))
        .collect::<Vec<_>>()
        .join(" ");
    let names = published
        .iter()
        .map(Face::bus_name)
        .collect::<Vec<_>>()
        .join(" ");
    tracing::info!(
        faces = faces.as_str(),
        names = names.as_str(),
        "the D-Bus faces are published"
    );
    events(DbusEvent::Ready);
    published
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A bus on which the names of `owned` belong to another process and the names of
    /// `failing` cannot be requested; it records what is asked of it.
    #[derive(Default)]
    struct FakeHost {
        owned: Vec<Face>,
        failing: Vec<Face>,
        log: RefCell<Vec<String>>,
    }

    impl FaceHost for FakeHost {
        type Error = &'static str;

        async fn serve(&self, face: Face) -> Result<(), Self::Error> {
            self.log.borrow_mut().push(format!("serve {face:?}"));
            Ok(())
        }

        async fn request_name(&self, face: Face) -> Result<bool, Self::Error> {
            self.log
                .borrow_mut()
                .push(format!("request {}", face.bus_name()));
            if self.failing.contains(&face) {
                return Err("the bus refused");
            }
            Ok(!self.owned.contains(&face))
        }

        async fn withdraw(&self, face: Face) {
            self.log.borrow_mut().push(format!("withdraw {face:?}"));
        }
    }

    fn run(host: &FakeHost, faces: &Faces) -> (Faces, Vec<DbusEvent>) {
        let events = RefCell::new(Vec::new());
        let published = async_io::block_on(publish(host, faces, &|e| events.borrow_mut().push(e)));
        (published, events.into_inner())
    }

    #[test]
    fn each_face_is_served_before_its_name_is_taken_then_ready() {
        let host = FakeHost::default();
        let (published, events) = run(&host, &Faces::all());

        assert_eq!(published, Faces::all());
        assert_eq!(events, [DbusEvent::Ready]);
        assert_eq!(
            host.log.into_inner(),
            [
                "serve ScreenCast",
                "request org.gnome.Mutter.ScreenCast",
                "serve DisplayConfig",
                "request org.gnome.Mutter.DisplayConfig",
                "serve Introspect",
                "request org.gnome.Shell.Introspect",
                "serve ServiceChannel",
                "request org.gnome.Mutter.ServiceChannel",
                "serve Screenshot",
                "request org.gnome.Shell.Screenshot",
                "serve ScreenSaver",
                "request org.freedesktop.ScreenSaver",
                "serve PowerManagement",
                "request org.freedesktop.PowerManagement",
                "serve RemoteDesktop",
                "request org.gnome.Mutter.RemoteDesktop",
                "serve InputCapture",
                "request org.gnome.Mutter.InputCapture",
                "serve GlobalShortcuts",
                "request org.freedesktop.impl.portal.desktop.kokewm",
            ]
        );
    }

    /// m3-plan 3 の 17: a name another process owns is not queued for: that face is
    /// withdrawn, the app hears of it, and Ready still comes.
    #[test]
    fn a_face_whose_name_another_process_owns_is_dropped() {
        let host = FakeHost {
            owned: vec![Face::Introspect],
            ..FakeHost::default()
        };
        let (published, events) = run(&host, &Faces::all());

        assert_eq!(
            published,
            Faces::none()
                .with(Face::ScreenCast)
                .with(Face::DisplayConfig)
                .with(Face::ServiceChannel)
                .with(Face::Screenshot)
                .with(Face::ScreenSaver)
                .with(Face::PowerManagement)
                .with(Face::RemoteDesktop)
                .with(Face::InputCapture)
                .with(Face::GlobalShortcuts)
        );
        assert_eq!(
            events,
            [
                DbusEvent::NameLost("org.gnome.Shell.Introspect"),
                DbusEvent::Ready
            ]
        );
        let log = host.log.into_inner();
        let withdrawn = log.iter().position(|l| l == "withdraw Introspect");
        let next = log.iter().position(|l| l == "serve ServiceChannel");
        assert!(
            withdrawn.is_some() && withdrawn < next,
            "withdrawn before the next face: {log:?}"
        );
    }

    #[test]
    fn a_face_whose_name_cannot_be_requested_is_dropped() {
        let host = FakeHost {
            failing: vec![Face::DisplayConfig],
            ..FakeHost::default()
        };
        let faces = Faces::none().with(Face::DisplayConfig);
        let (published, events) = run(&host, &faces);

        assert!(published.is_empty());
        assert_eq!(
            events,
            [
                DbusEvent::NameLost("org.gnome.Mutter.DisplayConfig"),
                DbusEvent::Ready
            ]
        );
    }

    /// judgment-log 138: one INFO line names the faces published and their names, before
    /// Ready; a face whose name another process owns is not in it (its WARN says so). Each
    /// list is one string, which kokewm's log format quotes (a `%` field would be written
    /// bare, its spaces running into the next field).
    #[test]
    fn the_faces_published_are_told_in_one_info_line() {
        let host = FakeHost {
            owned: vec![Face::Introspect],
            ..FakeHost::default()
        };
        let faces = Faces::none()
            .with(Face::DisplayConfig)
            .with(Face::Introspect)
            .with(Face::ScreenSaver);
        let ((_, events), log) = crate::log_capture::capture(|| run(&host, &faces));

        assert_eq!(events.last(), Some(&DbusEvent::Ready));
        let told: Vec<_> = log
            .iter()
            .filter(|e| e.message == "the D-Bus faces are published")
            .collect();
        assert_eq!(told.len(), 1, "{log:?}");
        assert_eq!(told[0].level, tracing::Level::INFO);
        assert_eq!(told[0].field("faces"), Some("DisplayConfig ScreenSaver"));
        assert_eq!(
            told[0].field("names"),
            Some("org.gnome.Mutter.DisplayConfig org.freedesktop.ScreenSaver")
        );
        assert_eq!(
            told[0].written("faces"),
            Some("\"DisplayConfig ScreenSaver\"")
        );
        assert_eq!(
            told[0].written("names"),
            Some("\"org.gnome.Mutter.DisplayConfig org.freedesktop.ScreenSaver\"")
        );
        let warned: Vec<_> = log
            .iter()
            .filter(|e| e.level == tracing::Level::WARN)
            .map(|e| e.field("name"))
            .collect();
        assert_eq!(warned, [Some("org.gnome.Shell.Introspect")]);
    }

    #[test]
    fn no_face_publishes_nothing_and_is_ready() {
        let host = FakeHost::default();
        let (published, events) = run(&host, &Faces::none());

        assert!(published.is_empty());
        assert_eq!(events, [DbusEvent::Ready]);
        assert!(host.log.into_inner().is_empty());
    }
}
