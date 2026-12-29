// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl prints of the toplevels and workspaces a taskbar sees (m6-plan I4), and of the
//! switchable shares.

use std::borrow::Cow;
use std::fmt::Write as _;

use koke_ipc::reply::{SwitchableShare, SwitchableShares, ToplevelList, Workspaces};

/// One window a line: `ID APP_ID on OUTPUT`, then its states in parentheses (an empty app_id
/// and no output show as `-`; an app_id as a [`word`]). Where it is and its workspace are
/// `--json`'s to tell.
pub(super) fn toplevels(t: &ToplevelList) -> String {
    let mut text = String::new();
    if t.toplevels.is_empty() {
        text.push_str("no mapped windows\n");
    }
    for toplevel in t.toplevels.iter().map(|listed| &listed.info) {
        let app_id = if toplevel.app_id.is_empty() {
            Cow::Borrowed("-")
        } else {
            word(&toplevel.app_id)
        };
        let output = toplevel.output.as_deref().unwrap_or("-");
        let _ = write!(text, "{} {app_id} on {output}", toplevel.id);
        if !toplevel.state.is_empty() {
            let _ = write!(text, " ({})", toplevel.state.join(", "));
        }
        text.push('\n');
    }
    text
}

/// One workspace a line: `ID NAME on OUTPUT` (the name as a [`word`]), its cell, and
/// `(active)` when its output shows it; one of no output is `on no output`.
pub(super) fn workspaces(w: &Workspaces) -> String {
    let mut text = String::new();
    if w.workspaces.is_empty() {
        text.push_str("no workspaces (the policy declared no groups)\n");
    }
    for workspace in &w.workspaces {
        let output = workspace.output.as_deref().unwrap_or("no output");
        let _ = write!(
            text,
            "{} {} on {output}",
            workspace.id,
            word(&workspace.name)
        );
        if let Some([column, row]) = workspace.coordinates {
            let _ = write!(text, " at {column},{row}");
        }
        if workspace.active {
            text.push_str(" (active)");
        }
        text.push('\n');
    }
    text
}

/// One share a line: what it shows.
pub(super) fn shares(s: &SwitchableShares) -> String {
    let mut text = String::new();
    if s.shares.is_empty() {
        text.push_str("no switchable share is running\n");
    }
    for share in &s.shares {
        let _ = match share {
            SwitchableShare::Nothing => writeln!(text, "nothing"),
            SwitchableShare::Window(id) => writeln!(text, "window {id}"),
            SwitchableShare::Output(name) => writeln!(text, "output {name}"),
        };
    }
    text
}

/// A name a client or the policy chose, as one word of a line: as it is, or quoted and escaped
/// as Rust writes a string (`"my app\\n"`) when it would read two ways: empty, `-`, or with a
/// space, a control, a quote or a backslash (CP-M6-4 H5-C1).
fn word(name: &str) -> Cow<'_, str> {
    let plain = !name.is_empty()
        && name != "-"
        && !name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\');
    if plain {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!("{name:?}"))
    }
}

#[cfg(test)]
mod tests {
    use koke_ipc::event::ToplevelInfo;
    use koke_ipc::reply::{
        Geometry, ListedToplevel, SwitchableShare, SwitchableShares, ToplevelList, Workspace,
        Workspaces,
    };

    use super::{shares, toplevels, workspaces};

    #[test]
    fn a_share_a_line_tells_what_it_shows() {
        let none = SwitchableShares { shares: vec![] };
        assert_eq!(shares(&none), "no switchable share is running\n");
        let three = SwitchableShares {
            shares: vec![
                SwitchableShare::Nothing,
                SwitchableShare::Window("0000002a.7".into()),
                SwitchableShare::Output("DP-2".into()),
            ],
        };
        assert_eq!(shares(&three), "nothing\nwindow 0000002a.7\noutput DP-2\n");
    }

    fn listed(info: ToplevelInfo) -> ListedToplevel {
        ListedToplevel {
            info,
            geometry: Some(Geometry {
                x: 10.0,
                y: 20.0,
                width: 800.0,
                height: 600.0,
            }),
            workspace: Some(2),
        }
    }

    #[test]
    fn a_window_a_line_with_its_output_and_states() {
        let toplevel = |id: &str, app_id: &str, output: Option<&str>, state: &[&str]| {
            listed(ToplevelInfo {
                id: id.into(),
                app_id: app_id.into(),
                output: output.map(Into::into),
                state: state.iter().map(|&s| s.into()).collect(),
            })
        };
        let list = ToplevelList {
            toplevels: vec![
                toplevel("a.1", "foot", Some("DP-2"), &["activated", "maximized"]),
                toplevel("a.2", "", None, &["minimized"]),
                toplevel("a.3", "mpv", Some("DP-4"), &[]),
            ],
        };
        assert_eq!(
            toplevels(&list),
            "a.1 foot on DP-2 (activated, maximized)\na.2 - on - (minimized)\n\
             a.3 mpv on DP-4\n"
        );
        let none = ToplevelList { toplevels: vec![] };
        assert_eq!(toplevels(&none), "no mapped windows\n");
    }

    #[test]
    fn a_workspace_a_line_with_its_output_cell_and_whether_it_shows() {
        let list = Workspaces {
            workspaces: vec![
                Workspace {
                    id: 1,
                    name: "1".into(),
                    output: Some("DP-2".into()),
                    coordinates: Some([0, 0]),
                    active: true,
                },
                Workspace {
                    id: 2,
                    name: "web".into(),
                    output: Some("DP-2".into()),
                    coordinates: None,
                    active: false,
                },
                Workspace {
                    id: 13,
                    name: "13".into(),
                    output: None,
                    coordinates: None,
                    active: false,
                },
            ],
        };
        assert_eq!(
            workspaces(&list),
            "1 1 on DP-2 at 0,0 (active)\n2 web on DP-2\n13 13 on no output\n"
        );
        let none = Workspaces { workspaces: vec![] };
        assert_eq!(
            workspaces(&none),
            "no workspaces (the policy declared no groups)\n"
        );
    }

    // CP-M6-4's H5-C1 (J-4647's R3): a name with a space, a line's end, a quote or a control
    // shows quoted and escaped, so that each line still reads one way; so does a name of `-`,
    // which an empty one shows as.
    #[test]
    fn a_name_that_would_read_two_ways_shows_quoted() {
        let list = ToplevelList {
            toplevels: vec![
                listed(ToplevelInfo {
                    id: "a.1".into(),
                    app_id: "my app\non DP-9".into(),
                    output: Some("DP-2".into()),
                    state: vec![],
                }),
                listed(ToplevelInfo {
                    id: "a.2".into(),
                    app_id: "-".into(),
                    output: None,
                    state: vec![],
                }),
                listed(ToplevelInfo {
                    id: "a.3".into(),
                    app_id: "say \"hi\"\t".into(),
                    output: None,
                    state: vec![],
                }),
            ],
        };
        assert_eq!(
            toplevels(&list),
            "a.1 \"my app\\non DP-9\" on DP-2\na.2 \"-\" on -\na.3 \"say \\\"hi\\\"\\t\" on -\n"
        );
        let list = Workspaces {
            workspaces: vec![
                Workspace {
                    id: 1,
                    name: "web on DP-9 (active)".into(),
                    output: Some("DP-2".into()),
                    coordinates: None,
                    active: false,
                },
                Workspace {
                    id: 2,
                    name: String::new(),
                    output: None,
                    coordinates: None,
                    active: false,
                },
            ],
        };
        assert_eq!(
            workspaces(&list),
            "1 \"web on DP-9 (active)\" on DP-2\n2 \"\" on no output\n"
        );
    }
}
