// SPDX-License-Identifier: GPL-3.0-or-later
//! The file the sessions are kept in: JSON of [`VERSION`], one object
//! `{"version":1,"sessions":[...]}` with a session's object on each line (ADR-038 decision 5).
//!
//! It is written up to a length: the sessions of the user's programs go in first, then the
//! sandboxed applications', each application's up to a share of it, and of either the ones used
//! last first. One that remembers no toplevel does not go in.
//!
//! A file of another version and one that is not of this form are refused. A toplevel whose
//! rectangles are none, or past every bound, is left out alone.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use serde::{Deserialize, Serialize};

use super::remembered::{Remembered, Workspace};
use super::store::{Owner, Session, Sessions, Toplevel};
use crate::output::configure::HeadIdentity;
use crate::protocols::xdg_session_management::SessionId;
use crate::wm::Home;
use crate::wm::ops::{TiledEdges, WindowMode};

/// The version of the form.
pub(crate) const VERSION: u32 = 1;

/// The part of the file's length one sandboxed application's sessions may take: one over this.
const SANDBOX_SHARE: usize = 8;

/// Why a file is not read. It is told in the log, and quotes nothing of the file: that has the
/// applications' ids and the names of their windows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FormatError {
    #[error("not kokeWM's form (line {}, column {})", .0.line(), .0.column())]
    Json(serde_json::Error),
    #[error("version {0} (this kokeWM reads {VERSION})")]
    Version(u32),
}

/// The file of `sessions`, at most `max` bytes, and how many sessions did not fit.
pub(crate) fn encode(sessions: &Sessions, max: usize) -> Result<(Vec<u8>, usize), FormatError> {
    let head = format!("{{\"version\":{VERSION},\"sessions\":[\n");
    let tail = "\n]}\n";
    let mut in_order: Vec<_> = sessions
        .iter()
        .filter(|(_, session)| !session.toplevels.is_empty())
        .collect();
    in_order.sort_by_key(|(_, session)| (session.owner != Owner::User, Reverse(session.used)));
    let mut of_sandboxes: BTreeMap<&Owner, usize> = BTreeMap::new();
    let mut bytes = head.into_bytes();
    let mut left_out = 0;
    let mut written = 0;
    for (id, session) in in_order {
        let one = serde_json::to_vec(&SessionForm::of(id, session)).map_err(FormatError::Json)?;
        let separator = if written == 0 { "" } else { ",\n" };
        let theirs = of_sandboxes.entry(&session.owner).or_default();
        let past_share = session.owner != Owner::User && *theirs + one.len() > max / SANDBOX_SHARE;
        if past_share || bytes.len() + separator.len() + one.len() + tail.len() > max {
            left_out += 1;
            continue;
        }
        *theirs += one.len();
        bytes.extend_from_slice(separator.as_bytes());
        bytes.extend_from_slice(&one);
        written += 1;
    }
    bytes.extend_from_slice(tail.as_bytes());
    Ok((bytes, left_out))
}

/// The sessions of the file `bytes`.
pub(crate) fn decode(bytes: &[u8]) -> Result<BTreeMap<SessionId, Session>, FormatError> {
    // The version first: another version's sessions may have another form.
    let Versioned { version } = serde_json::from_slice(bytes).map_err(FormatError::Json)?;
    if version != VERSION {
        return Err(FormatError::Version(version));
    }
    let form: FileForm = serde_json::from_slice(bytes).map_err(FormatError::Json)?;
    Ok(form
        .sessions
        .into_iter()
        .map(SessionForm::session)
        .collect())
}

#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

#[derive(Deserialize)]
struct FileForm {
    sessions: Vec<SessionForm>,
}

#[derive(Serialize, Deserialize)]
struct SessionForm {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sandbox: Option<SandboxForm>,
    used: u64,
    toplevels: Vec<ToplevelForm>,
}

#[derive(Serialize, Deserialize)]
struct SandboxForm {
    engine: String,
    app_id: String,
}

#[derive(Serialize, Deserialize)]
struct ToplevelForm {
    name: String,
    used: u64,
    place: HomeForm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    home: Option<HomeForm>,
    after_fullscreen: ModeForm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snapped: Option<EdgesForm>,
    tiled: EdgesForm,
    minimized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<WorkspaceForm>,
}

/// Where a window was on a monitor (`wm::Home`).
#[derive(Serialize, Deserialize)]
struct HomeForm {
    monitor: MonitorForm,
    /// The monitor's rectangle, and the window's on it: left, top, width, height.
    area: [f64; 4],
    frame: [f64; 4],
    mode: ModeForm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own: Option<[f64; 4]>,
}

#[derive(Serialize, Deserialize)]
struct MonitorForm {
    make: String,
    model: String,
    serial: String,
    connector: String,
}

#[derive(Serialize, Deserialize)]
struct WorkspaceForm {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    monitor: Option<MonitorForm>,
    column: u32,
    row: u32,
}

#[derive(Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ModeForm {
    Normal,
    Maximized,
    Fullscreen,
}

/// Left, right, top, bottom.
#[derive(Copy, Clone, Serialize, Deserialize)]
struct EdgesForm([bool; 4]);

impl SessionForm {
    fn of(id: &SessionId, session: &Session) -> Self {
        Self {
            id: id.0.clone(),
            sandbox: match &session.owner {
                Owner::User => None,
                Owner::Sandboxed { engine, app_id } => Some(SandboxForm {
                    engine: engine.clone(),
                    app_id: app_id.clone(),
                }),
            },
            used: session.used,
            toplevels: session
                .toplevels
                .iter()
                .map(|(name, toplevel)| ToplevelForm::of(name, toplevel))
                .collect(),
        }
    }

    fn session(self) -> (SessionId, Session) {
        let owner = self
            .sandbox
            .map_or(Owner::User, |sandbox| Owner::Sandboxed {
                engine: sandbox.engine,
                app_id: sandbox.app_id,
            });
        let toplevels = self
            .toplevels
            .into_iter()
            .filter_map(ToplevelForm::toplevel)
            .collect();
        let session = Session {
            owner,
            used: self.used,
            toplevels,
        };
        (SessionId(self.id), session)
    }
}

impl ToplevelForm {
    fn of(name: &str, toplevel: &Toplevel) -> Self {
        let window = &toplevel.window;
        Self {
            name: name.to_owned(),
            used: toplevel.used,
            place: HomeForm::of(&window.place),
            home: window.home.as_ref().map(HomeForm::of),
            after_fullscreen: window.after_fullscreen.into(),
            snapped: window.snapped.map(EdgesForm::from),
            tiled: window.tiled.into(),
            minimized: window.minimized,
            workspace: window.workspace.as_ref().map(|workspace| WorkspaceForm {
                monitor: workspace.monitor.as_ref().map(MonitorForm::of),
                column: workspace.cell.0,
                row: workspace.cell.1,
            }),
        }
    }

    /// `None`: a rectangle of it is none, or past every bound.
    fn toplevel(self) -> Option<(String, Toplevel)> {
        let home = match self.home {
            Some(home) => Some(home.home()?),
            None => None,
        };
        let window = Remembered {
            place: self.place.home()?,
            home,
            after_fullscreen: self.after_fullscreen.into(),
            snapped: self.snapped.map(TiledEdges::from),
            tiled: self.tiled.into(),
            minimized: self.minimized,
            workspace: self.workspace.map(|workspace| Workspace {
                monitor: workspace.monitor.map(MonitorForm::head),
                cell: (workspace.column, workspace.row),
            }),
        };
        let used = self.used;
        let toplevel = Toplevel { used, window };
        (toplevel.window.is_within_bounds()).then_some((self.name, toplevel))
    }
}

impl HomeForm {
    fn of(home: &Home) -> Self {
        Self {
            monitor: MonitorForm::of(home.head()),
            area: edges(home.monitor()),
            frame: edges(home.recorded()),
            mode: home.was().into(),
            own: home.own().map(edges),
        }
    }

    fn home(self) -> Option<Home> {
        let own = match self.own {
            Some(own) => Some(rect(own)?),
            None => None,
        };
        Some(Home::left(
            self.monitor.head(),
            rect(self.area)?,
            rect(self.frame)?,
            self.mode.into(),
            own,
        ))
    }
}

impl MonitorForm {
    fn of(head: &HeadIdentity) -> Self {
        Self {
            make: head.make.clone(),
            model: head.model.clone(),
            serial: head.serial.clone(),
            connector: head.connector.clone(),
        }
    }

    fn head(self) -> HeadIdentity {
        HeadIdentity {
            make: self.make,
            model: self.model,
            serial: self.serial,
            connector: self.connector,
        }
    }
}

fn edges(rect: Rect<f64, GlobalLogical>) -> [f64; 4] {
    [rect.left(), rect.top(), rect.width(), rect.height()]
}

fn rect([left, top, width, height]: [f64; 4]) -> Option<Rect<f64, GlobalLogical>> {
    let size = Size::new(width, height).ok()?;
    Rect::new(Point::new(left, top), size).ok()
}

impl From<WindowMode> for ModeForm {
    fn from(mode: WindowMode) -> Self {
        match mode {
            WindowMode::Normal => Self::Normal,
            WindowMode::Maximized => Self::Maximized,
            WindowMode::Fullscreen => Self::Fullscreen,
        }
    }
}

impl From<ModeForm> for WindowMode {
    fn from(mode: ModeForm) -> Self {
        match mode {
            ModeForm::Normal => Self::Normal,
            ModeForm::Maximized => Self::Maximized,
            ModeForm::Fullscreen => Self::Fullscreen,
        }
    }
}

impl From<TiledEdges> for EdgesForm {
    fn from(edges: TiledEdges) -> Self {
        Self([edges.left, edges.right, edges.top, edges.bottom])
    }
}

impl From<EdgesForm> for TiledEdges {
    fn from(EdgesForm([left, right, top, bottom]): EdgesForm) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::{FormatError, decode, encode};
    use crate::app::session_restore::remembered::testing::{monitor, rect, window_at};
    use crate::app::session_restore::remembered::{Remembered, Workspace};
    use crate::app::session_restore::store::{Owner, Session, Toplevel};
    use crate::protocols::xdg_session_management::SessionId;
    use crate::wm::Home;
    use crate::wm::ops::{TiledEdges, WindowMode};

    fn session(owner: Owner, used: u64, windows: Vec<(&str, Remembered)>) -> Session {
        let toplevels = windows
            .into_iter()
            .map(|(name, window)| (name.to_owned(), Toplevel { used, window }))
            .collect();
        Session {
            owner,
            used,
            toplevels,
        }
    }

    fn full() -> Remembered {
        let area = rect(1920.0, -100.0, 2560.0, 1440.0);
        let place = |mode| {
            let own = Some(rect(2000.5, 10.25, 640.0, 480.0));
            Home::left(monitor("S \"1\""), area, area, mode, own)
        };
        Remembered {
            place: place(WindowMode::Fullscreen),
            home: Some(place(WindowMode::Maximized)),
            after_fullscreen: WindowMode::Maximized,
            snapped: Some(TiledEdges {
                left: true,
                ..TiledEdges::NONE
            }),
            tiled: TiledEdges {
                bottom: true,
                ..TiledEdges::NONE
            },
            minimized: true,
            workspace: Some(Workspace {
                monitor: Some(monitor("T")),
                cell: (2, 1),
            }),
        }
    }

    fn sessions() -> BTreeMap<SessionId, Session> {
        let sandboxed = Owner::Sandboxed {
            engine: "flatpak".into(),
            app_id: "org.example.App".into(),
        };
        BTreeMap::from([
            (
                SessionId("one".into()),
                session(
                    Owner::User,
                    7,
                    vec![("main", full()), ("二", window_at(3.0))],
                ),
            ),
            (
                SessionId("two".into()),
                session(sandboxed, 9, vec![("w", window_at(1.0))]),
            ),
        ])
    }

    /// The file of `sessions`, at most `max` bytes, and how many did not fit.
    fn written(sessions: &BTreeMap<SessionId, Session>, max: usize) -> (Vec<u8>, usize) {
        let shared = sessions.iter();
        let shared = shared.map(|(id, session)| (id.clone(), Arc::new(session.clone())));
        encode(&shared.collect(), max).expect("written")
    }

    fn ids(bytes: &[u8]) -> Vec<String> {
        let read = decode(bytes).expect("read");
        read.into_keys().map(|id| id.0).collect()
    }

    #[test]
    fn what_is_written_reads_as_it_was() {
        let (bytes, left_out) = written(&sessions(), 1 << 20);
        assert_eq!(left_out, 0);
        assert_eq!(decode(&bytes).expect("read"), sessions());
        let none = written(&BTreeMap::new(), 1 << 20).0;
        assert_eq!(decode(&none).expect("read"), BTreeMap::new());
    }

    #[test]
    fn a_session_that_remembers_nothing_is_not_written() {
        let mut sessions = sessions();
        sessions.insert(
            SessionId("empty".into()),
            session(Owner::User, 10, Vec::new()),
        );
        let (bytes, left_out) = written(&sessions, 1 << 20);
        assert_eq!(left_out, 0);
        assert_eq!(ids(&bytes), ["one", "two"]);
    }

    #[test]
    fn the_sessions_used_longest_ago_are_left_out_of_a_full_file() {
        let of = |used| session(Owner::User, used, vec![("w", window_at(1.0))]);
        let sessions = BTreeMap::from([
            (SessionId("a".into()), of(8)),
            (SessionId("b".into()), of(7)),
            (SessionId("c".into()), of(9)),
        ]);
        let whole = written(&sessions, 1 << 20).0.len();
        let (bytes, left_out) = written(&sessions, whole - 1);
        assert!(bytes.len() < whole);
        assert_eq!(left_out, 1);
        assert_eq!(ids(&bytes), ["a", "c"]);
    }

    /// Whatever names its windows have, a sandboxed application leaves the others their room.
    #[test]
    fn a_sandboxed_application_takes_its_share_of_the_file_alone() {
        const MAX: usize = 16 << 10;
        let of = |app_id: &str| Owner::Sandboxed {
            engine: "flatpak".into(),
            app_id: app_id.into(),
        };
        let mut sessions = sessions();
        let name = "\u{1}".repeat(120);
        for n in 0..8 {
            let id = SessionId(format!("greedy-{n}"));
            let one = session(of("org.greedy"), 100 + n, vec![(&name, window_at(1.0))]);
            sessions.insert(id, one);
        }
        let (bytes, left_out) = written(&sessions, MAX);
        assert!(left_out > 0);
        let kept = ids(&bytes);
        assert!(kept.contains(&"one".to_owned()) && kept.contains(&"two".to_owned()));
        assert!(kept.contains(&"greedy-7".to_owned()), "its newest");
        assert!(!kept.contains(&"greedy-0".to_owned()));
    }

    #[test]
    fn a_file_of_another_form_is_refused() {
        let written = written(&sessions(), 1 << 20).0;
        let text = String::from_utf8(written.clone()).expect("text");
        assert!(matches!(
            decode(text.replace("\"version\":1", "\"version\":2").as_bytes()),
            Err(FormatError::Version(2))
        ));
        for wrong in [&written[..written.len() / 2], b"{\"version\":1}", b""] {
            assert!(matches!(decode(wrong), Err(FormatError::Json(_))));
        }
    }

    #[test]
    fn the_error_quotes_nothing_of_the_file() {
        let wrong = b"{\"version\":1,\"sessions\":[\n{\"id\":\"a secret\",\"used\":\"a name\"}]}";
        let error = decode(wrong).expect_err("not the form").to_string();
        assert!(error.starts_with("not kokeWM's form (line 2, "), "{error}");
        assert!(
            !error.contains("secret") && !error.contains("name"),
            "{error}"
        );
    }

    /// One window's rectangle does not cost the others theirs.
    #[test]
    fn a_window_whose_rectangle_is_none_is_left_out_alone() {
        let text = String::from_utf8(written(&sessions(), 1 << 20).0).expect("text");
        assert_eq!(text.matches("[3.0,0.0,300.0").count(), 1);
        for wrong in ["[3.0,0.0,-300.0", "[3.0,0.0,1e300"] {
            let read = decode(text.replace("[3.0,0.0,300.0", wrong).as_bytes()).expect("read");
            let mut expected = sessions();
            let one = expected.get_mut(&SessionId("one".into())).expect("there");
            one.toplevels.remove("二");
            assert_eq!(read, expected, "{wrong}");
        }
    }
}
