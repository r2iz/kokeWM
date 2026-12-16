// SPDX-License-Identifier: GPL-3.0-or-later
//! X11 clients through xwayland-satellite (M2 D8, m2-plan 3.37, 6.4): the nested kokewm
//! opens an X display of the tests (`:90` on, its socket file and lock in the session's
//! runtime directory; X clients find its abstract socket), tells its clients `DISPLAY`, and
//! starts the real satellite on the first X connection, whose Wayland connection it tells
//! apart as the satellite's. xdpyinfo answers through it, and xterm shows a window that keys
//! typed on the host reach.

use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::input_client::INPUT_TIMEOUT;
use crate::nested_input::session_with_input;
use crate::pattern_window::BACKGROUND;
use crate::screen;

/// The programs the test runs, and their packages.
const PROGRAMS: [(&str, &str); 4] = [
    ("xwayland-satellite", "xwayland-satellite"),
    ("Xwayland", "xorg-xwayland"),
    ("xterm", "xterm"),
    ("xdpyinfo", "xorg-xdpyinfo"),
];
/// What is typed into xterm: capitals and punctuation take Shift.
const TYPED: &str = "Typed into xterm by kokeWM: 42!";
/// How long the satellite, Xwayland and xterm may take to show xterm's window.
const X_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

#[test]
fn nested_satellite_serves_xdpyinfo_and_xterm() {
    assert_installed();
    let artifacts = Artifacts::new("nested_satellite_serves_xdpyinfo_and_xterm");
    let xdpyinfo = artifacts.path("xdpyinfo.txt");
    let ready = artifacts.path("ready");
    let typed = artifacts.path("typed.txt");
    let script = format!(
        "xdpyinfo >'{}' 2>&1; exec xterm -e sh -c 'touch \"{}\"; IFS= read -r line; printf %s \"$line\" > \"{}\"' >'{}' 2>&1",
        xdpyinfo.display(),
        ready.display(),
        typed.display(),
        artifacts.path("xterm.log").display()
    );
    let mut s = session_with_input(artifacts, &["--run", &script]);

    wait_for_file(&ready, X_TIMEOUT);
    let display = display_of(&s.kokewm.log());
    let number: u32 = display[1..].parse().expect("a display number");
    assert!(number >= 90, "kokewm took the X display {display}");
    let info = fs::read_to_string(&xdpyinfo).expect("xdpyinfo's output");
    assert!(
        info.lines()
            .any(|l| l.starts_with("name of display:") && l.trim_end().ends_with(&display)),
        "xdpyinfo did not reach {display}: {info}"
    );
    assert!(info.contains("X.Org"), "{info}");
    // The satellite's Xwayland listens only on the sockets kokewm passed it.
    for path in [
        format!("/tmp/.X{number}-lock"),
        format!("/tmp/.X11-unix/X{number}"),
    ] {
        assert!(!Path::new(&path).exists(), "{path} was created");
    }
    let shown = screen::wait_until(&s.sway, X_TIMEOUT, |screen| {
        screen.bounding_box(BACKGROUND).is_some()
    });
    assert!(shown.is_ok(), "xterm's window did not show");

    s.sway
        .input()
        .type_text(&format!("{TYPED}\n"))
        .expect("the text is typed");

    let text = poll(INPUT_TIMEOUT, POLL, || {
        fs::read_to_string(&typed).ok().filter(|t| !t.is_empty())
    });
    assert_eq!(text.as_deref(), Some(TYPED));
    let log = s.kokewm.log();
    let started = log
        .lines()
        .filter(|l| l.contains("started client") && l.contains("Satellite"))
        .count();
    assert_eq!(started, 1, "the satellite started once");
    // Its connection is told apart as the satellite's (J-4280: the decorations' `xwayland`).
    let marked = log
        .lines()
        .filter(|l| l.contains("xwayland-satellite connected"))
        .count();
    assert_eq!(marked, 1, "the satellite's connection is marked as its");
    assert!(!log.contains(TYPED), "kokewm logged the typed text");
    s.close_from_host();
}

/// The X display kokewm logged that it listens on: `:<n>`.
fn display_of(log: &str) -> String {
    let line = log
        .lines()
        .find(|l| l.contains("X display listening"))
        .unwrap_or_else(|| panic!("kokewm logged no X display"));
    let value = line
        .split_once("display=")
        .map(|(_, rest)| rest.split_whitespace().next().unwrap_or_default())
        .unwrap_or_default();
    value.trim_matches('"').to_owned()
}

fn wait_for_file(path: &Path, timeout: Duration) {
    let found = poll(timeout, POLL, || path.exists().then_some(()));
    assert!(
        found.is_some(),
        "{} did not appear within {timeout:?}",
        path.display()
    );
}

fn assert_installed() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let missing: Vec<String> = PROGRAMS
        .iter()
        .filter(|(program, _)| {
            !std::env::split_paths(&path).any(|dir| is_executable(&dir.join(program)))
        })
        .map(|(program, package)| format!("{program} (package {package})"))
        .collect();
    assert!(
        missing.is_empty(),
        "install the X programs: {}",
        missing.join(", ")
    );
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
