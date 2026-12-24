// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl prints of the applications' global shortcuts (ADR-037).

use std::fmt::Write as _;

use koke_ipc::reply::{Shortcut, Shortcuts};

/// Each application's heading in `config.toml` (`[global_shortcuts."APP_ID"]`, with the
/// comment `# running` while it has its shortcuts bound), then its shortcuts a line each, indented:
/// `"ID": KEYS (NOTE, NOTE) - DESCRIPTION`. The ids are written as TOML strings, so that they
/// can be copied into the configuration.
pub(super) fn shortcuts(s: &Shortcuts) -> String {
    let mut text = String::new();
    if !s.portal {
        text.push_str(
            "kokeWM serves no GlobalShortcuts portal now, so no application can ask for \
             shortcuts: [portal] mutter in config.toml is off, or kokeWM's log says why\n",
        );
    }
    if s.apps.is_empty() {
        text.push_str(
            "no application asked for global shortcuts since kokeWM started, and config.toml \
             names none\n",
        );
    }
    for app in &s.apps {
        let _ = write!(text, "[global_shortcuts.{}]", toml_string(&app.app_id));
        if app.connected {
            text.push_str(" # running");
        }
        text.push('\n');
        for shortcut in &app.shortcuts {
            let _ = writeln!(text, "  {}", line(shortcut));
        }
    }
    if s.left_out > 0 {
        let _ = writeln!(text, "{} more are not listed", s.left_out);
    }
    text
}

fn line(shortcut: &Shortcut) -> String {
    let keys = shortcut.keys.as_deref();
    let mut text = format!(
        "{}: {}",
        toml_string(&shortcut.id),
        keys.unwrap_or("no keys")
    );
    let mut notes = Vec::new();
    if keys.is_some() && !shortcut.consume {
        notes.push("the focused window gets them too".to_owned());
    }
    if shortcut.auto {
        notes.push("by auto_assign".to_owned());
    }
    if let Some(problem) = &shortcut.problem {
        notes.push(problem.clone());
    }
    if let Some(preferred) = shortcut.preferred.as_ref().filter(|_| keys.is_none()) {
        notes.push(format!("it asks for {}", printable(preferred)));
    }
    if !shortcut.asked {
        notes.push("no application asked for it since kokeWM started".to_owned());
    }
    if !notes.is_empty() {
        let _ = write!(text, " ({})", notes.join(", "));
    }
    if !shortcut.description.is_empty() {
        let _ = write!(text, " - {}", printable(&shortcut.description));
    }
    text
}

/// `text` as a TOML basic string.
fn toml_string(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", printable(&escaped))
}

/// `text`, an application's, with what does not print (controls, and the marks that turn the
/// direction of what follows) escaped as TOML does.
fn printable(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let prints = matches!(c, '"' | '\'' | '\\') || c.escape_debug().len() == 1;
        let _ = match (prints, u32::from(c)) {
            (true, _) => write!(out, "{c}"),
            (false, code @ 0..=0xffff) => write!(out, "\\u{code:04x}"),
            (false, code) => write!(out, "\\U{code:08x}"),
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use koke_ipc::reply::{Shortcut, ShortcutApp, Shortcuts};

    use super::shortcuts;

    fn shortcut(id: &str, keys: Option<&str>, description: &str) -> Shortcut {
        Shortcut {
            id: id.into(),
            description: description.into(),
            asked: true,
            keys: keys.map(Into::into),
            consume: keys.is_some(),
            ..Shortcut::default()
        }
    }

    fn list(apps: Vec<ShortcutApp>) -> Shortcuts {
        Shortcuts {
            portal: true,
            auto_assign: true,
            apps,
            left_out: 0,
        }
    }

    #[test]
    fn a_shortcut_a_line_under_its_applications_heading() {
        let talk = ShortcutApp {
            app_id: "org.example.Talk".into(),
            connected: true,
            shortcuts: vec![
                Shortcut {
                    consume: false,
                    ..shortcut("talk", Some("F13"), "Push to talk")
                },
                Shortcut {
                    auto: true,
                    preferred: Some("CTRL+ALT+m".into()),
                    ..shortcut("mute", Some("Ctrl+Alt+m"), "")
                },
                Shortcut {
                    preferred: Some("t".into()),
                    ..shortcut("deafen", None, "Deafen")
                },
                Shortcut {
                    problem: Some("Super+Return is bound already".into()),
                    ..shortcut("menu", None, "")
                },
            ],
        };
        let other = ShortcutApp {
            app_id: String::new(),
            connected: false,
            shortcuts: vec![Shortcut {
                asked: false,
                ..shortcut("an \"id\"", Some("F14"), "")
            }],
        };
        assert_eq!(
            shortcuts(&list(vec![talk, other])),
            "[global_shortcuts.\"org.example.Talk\"] # running\n\
             \x20 \"talk\": F13 (the focused window gets them too) - Push to talk\n\
             \x20 \"mute\": Ctrl+Alt+m (by auto_assign)\n\
             \x20 \"deafen\": no keys (it asks for t) - Deafen\n\
             \x20 \"menu\": no keys (Super+Return is bound already)\n\
             [global_shortcuts.\"\"]\n\
             \x20 \"an \\\"id\\\"\": F14 (no application asked for it since kokeWM started)\n"
        );
    }

    #[test]
    fn nothing_to_list_is_said_and_so_is_a_portal_not_served() {
        let none = list(Vec::new());
        assert!(shortcuts(&none).starts_with("no application asked"));
        let unserved = Shortcuts {
            portal: false,
            ..none
        };
        assert!(shortcuts(&unserved).starts_with("kokeWM serves no GlobalShortcuts portal"));
        let cut = Shortcuts {
            left_out: 3,
            ..list(Vec::new())
        };
        assert!(shortcuts(&cut).ends_with("\n3 more are not listed\n"));
    }

    /// What an application says is no other line and turns nothing around on a terminal.
    #[test]
    fn what_does_not_print_is_escaped() {
        let app = ShortcutApp {
            app_id: "a\\b".into(),
            connected: false,
            shortcuts: vec![shortcut("\u{202e}x\n", None, "日本語 \u{1b}[31m'\u{e0001}")],
        };
        assert_eq!(
            shortcuts(&list(vec![app])),
            "[global_shortcuts.\"a\\\\b\"]\n\
             \x20 \"\\u202ex\\u000a\": no keys - 日本語 \\u001b[31m'\\U000e0001\n"
        );
    }
}
