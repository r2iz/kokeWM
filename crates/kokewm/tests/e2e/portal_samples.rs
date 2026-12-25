// SPDX-License-Identifier: GPL-3.0-or-later
//! The portal samples of `data/` (m3-plan 3 の 15–16, P1, P7), which the user installs: the
//! portals' configuration names each interface in full and gives the screen capture only
//! to xdg-desktop-portal-gnome over kokeWM's Mutter-compatible faces (the final path), or
//! to xdpw (the interim one); Inhibit goes to xdg-desktop-portal-gtk in both (the user's
//! answer of 2026-12-10, judgment-log 150) and GlobalShortcuts to kokeWM itself (ADR-037),
//! which `kokewm.portal` tells xdg-desktop-portal of; Access and the rest stay KDE's. xdpw's
//! own sample picks with wofi or slurp.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Each section's keys and values.
type Sections = BTreeMap<String, BTreeMap<String, String>>;

/// The INI `file` of the workspace's `data/`, read by [`read_ini`].
fn ini(file: &str) -> Sections {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data")
        .join(file);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    read_ini(&text).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// The sections of the INI `text`, or what is wrong with it.
fn read_ini(text: &str) -> Result<Sections, String> {
    let mut sections = BTreeMap::new();
    let mut section = String::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_owned();
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("not a key: {line:?}"))?;
        let previous = sections
            .entry(section.clone())
            .or_insert_with(BTreeMap::new)
            .insert(key.trim().to_owned(), value.trim().to_owned());
        if previous.is_some() {
            return Err(format!("{key} twice"));
        }
    }
    Ok(sections)
}

/// U1210#9: a line is a comment to the reader as to GLib's key-file reader, which
/// xdg-desktop-portal reads its portals' configuration with, only when it starts with `#`. A
/// line that starts with `;` (a comment in other INI dialects) is none there: a key when it
/// holds `=`, else a line that keeps the whole file from being read. The reader takes it the
/// same way, so that a sample with one fails here (xdpw's own sample too, though xdpw reads
/// it with a reader of its own: the samples keep to the comments both take).
#[test]
fn a_line_that_starts_with_a_semicolon_is_no_comment() {
    assert_eq!(
        read_ini("[preferred]\n; a comment elsewhere\ndefault=kde\n"),
        Err("not a key: \"; a comment elsewhere\"".to_owned()),
        "a ';' line was read as a comment"
    );
}

/// m3-plan P7 and 3 の 16: ScreenCast and Screenshot are gnome's; Access is not (gnome's
/// hands its dialog to GNOME Shell, which kokeWM is not: a Screenshot without a permission
/// would fail). Inhibit is gtk's (judgment-log 150): KDE's asks PowerDevil, which a kokeWM
/// session lacks, while gtk's is inferred to call org.freedesktop.ScreenSaver, which kokeWM
/// serves. RemoteDesktop with its clipboard and InputCapture are
/// gnome's over kokeWM's faces (ADR-042).
#[test]
fn the_portals_sample_gives_gnome_the_screen_capture_and_gtk_the_inhibit() {
    let sections = ini("kokewm-portals.conf");
    assert_eq!(sections.keys().collect::<Vec<_>>(), ["preferred"]);
    let preferred = &sections["preferred"];
    let expected: BTreeMap<String, String> = [
        ("default", "kde"),
        ("org.freedesktop.impl.portal.ScreenCast", "gnome"),
        ("org.freedesktop.impl.portal.Screenshot", "gnome"),
        ("org.freedesktop.impl.portal.RemoteDesktop", "gnome"),
        ("org.freedesktop.impl.portal.InputCapture", "gnome"),
        ("org.freedesktop.impl.portal.Clipboard", "gnome"),
        ("org.freedesktop.impl.portal.Inhibit", "gtk"),
        ("org.freedesktop.impl.portal.GlobalShortcuts", "kokewm"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    assert_eq!(preferred, &expected);
}

/// The way back keeps the Inhibit, the RemoteDesktop and the InputCapture of the main sample:
/// switching samples must not drop them.
#[test]
fn the_xdpw_portals_sample_gives_wlr_the_screen_capture_and_gtk_the_inhibit() {
    let sections = ini("kokewm-portals-wlr.conf");
    assert_eq!(sections.keys().collect::<Vec<_>>(), ["preferred"]);
    let preferred = &sections["preferred"];
    let expected: BTreeMap<String, String> = [
        ("default", "kde"),
        ("org.freedesktop.impl.portal.ScreenCast", "wlr"),
        ("org.freedesktop.impl.portal.Screenshot", "wlr"),
        ("org.freedesktop.impl.portal.RemoteDesktop", "gnome"),
        ("org.freedesktop.impl.portal.InputCapture", "gnome"),
        ("org.freedesktop.impl.portal.Clipboard", "gnome"),
        ("org.freedesktop.impl.portal.Inhibit", "gtk"),
        ("org.freedesktop.impl.portal.GlobalShortcuts", "kokewm"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    assert_eq!(preferred, &expected);
}

/// The configurations' `kokewm` is this file's name. That its name on the bus is the one
/// kokeWM takes, kokewm-core's `app::global_shortcuts::face_tests` shows with the real
/// xdg-desktop-portal.
#[test]
fn kokewms_own_backend_serves_the_global_shortcuts_alone() {
    let sections = ini("kokewm.portal");
    assert_eq!(sections.keys().collect::<Vec<_>>(), ["portal"]);
    let portal = &sections["portal"];
    assert_eq!(
        portal["DBusName"],
        "org.freedesktop.impl.portal.desktop.kokewm"
    );
    assert_eq!(
        portal["Interfaces"],
        "org.freedesktop.impl.portal.GlobalShortcuts;"
    );
}

#[test]
fn the_xdpw_sample_picks_with_wofi_or_slurp() {
    let sections = ini("xdg-desktop-portal-wlr.conf");
    let screencast = &sections["screencast"];
    let chooser = screencast["chooser_cmd"].split_whitespace().next();
    match screencast["chooser_type"].as_str() {
        "dmenu" => assert_eq!(chooser, Some("wofi")),
        "simple" => assert_eq!(chooser, Some("slurp")),
        other => panic!("chooser_type {other:?}"),
    }
}
