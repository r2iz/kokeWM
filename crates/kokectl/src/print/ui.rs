// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl prints of `debug ui` (m6-plan 3 の 49).

use std::fmt::Write as _;

use koke_ipc::reply::Ui;

/// The counts on one line, then one line per window: `ID APP_ID: SHOWS`, with the revision,
/// insets and nodes of a decorated window (and the insets of the emergency frame); then the
/// text form of a window asked for alone.
pub(super) fn ui(u: &Ui) -> String {
    let mut text = String::from("counts: ");
    if u.counts.is_empty() {
        text.push_str("none (kokeWM holds no decorations)");
    }
    let counts: Vec<String> = u
        .counts
        .iter()
        .map(|c| format!("{} {}", c.name, c.value))
        .collect();
    text += &counts.join(", ");
    text.push('\n');
    if u.windows.is_empty() {
        text.push_str("no mapped windows\n");
    }
    for w in &u.windows {
        let app_id = if w.app_id.is_empty() { "-" } else { &w.app_id };
        let _ = write!(text, "{} {app_id}: {}", w.id, w.shows);
        if let Some(revision) = w.revision {
            let _ = write!(text, " revision {revision}");
        }
        if matches!(w.shows.as_str(), "decorated" | "emergency") {
            let i = w.insets;
            let _ = write!(
                text,
                " insets {} {} {} {}",
                i.top, i.right, i.bottom, i.left
            );
        }
        if w.shows == "decorated" {
            let _ = write!(text, " nodes {}", w.nodes);
        }
        text.push('\n');
        if let Some(form) = &w.text {
            text.push_str(form);
            if !form.ends_with('\n') {
                text.push('\n');
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use koke_ipc::reply::{Ui, UiCount, UiInsets, UiWindow};

    use super::ui;

    fn window(id: &str, app_id: &str, shows: &str) -> UiWindow {
        UiWindow {
            id: id.into(),
            app_id: app_id.into(),
            shows: shows.into(),
            revision: None,
            insets: UiInsets::default(),
            nodes: 0,
            text: None,
            text_next: None,
        }
    }

    #[test]
    fn the_counts_then_a_window_a_line() {
        let insets = UiInsets {
            top: 28,
            right: 3,
            bottom: 3,
            left: 3,
        };
        let told = Ui {
            counts: vec![
                UiCount {
                    name: "nodes".into(),
                    value: 7,
                },
                UiCount {
                    name: "refused".into(),
                    value: 0,
                },
            ],
            windows: vec![
                UiWindow {
                    revision: Some(41),
                    insets: UiInsets { top: 25, ..insets },
                    nodes: 7,
                    ..window("0000002a.7", "foot", "decorated")
                },
                UiWindow {
                    insets,
                    ..window("0000002a.8", "", "emergency")
                },
                window("0000002a.9", "mpv", "bare"),
                window("0000002a.10", "new", "unknown"),
            ],
        };
        assert_eq!(
            ui(&told),
            "counts: nodes 7, refused 0\n\
             0000002a.7 foot: decorated revision 41 insets 25 3 3 3 nodes 7\n\
             0000002a.8 -: emergency insets 28 3 3 3\n\
             0000002a.9 mpv: bare\n\
             0000002a.10 new: unknown\n"
        );
    }

    #[test]
    fn one_window_comes_with_its_text_form() {
        let told = Ui {
            counts: vec![],
            windows: vec![UiWindow {
                revision: Some(3),
                nodes: 4,
                text: Some("# layout\nwindow 200x100\n".into()),
                text_next: None,
                ..window("0000002a.7", "foot", "decorated")
            }],
        };
        assert_eq!(
            ui(&told),
            "counts: none (kokeWM holds no decorations)\n\
             0000002a.7 foot: decorated revision 3 insets 0 0 0 0 nodes 4\n\
             # layout\n\
             window 200x100\n"
        );
        let none = Ui {
            counts: vec![],
            windows: vec![],
        };
        assert_eq!(
            ui(&none),
            "counts: none (kokeWM holds no decorations)\nno mapped windows\n"
        );
    }
}
