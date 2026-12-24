// SPDX-License-Identifier: GPL-3.0-or-later
//! Which system bus a session asks logind on (ADR-024).

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use koke_dbus::BusAddress;

use super::system_bus;

/// Login managers do not name the system bus to a session: a session on the machine's own
/// seat takes the standard address then, and no other session does. An address that is named
/// is taken as it is, whatever it is (an empty one too).
#[test]
fn only_a_session_on_the_seat_finds_the_standard_system_bus() {
    let standard = "unix:path=/run/dbus/system_bus_socket";
    for (named, on_seat, expected) in [
        (None, true, Some(standard)),
        (None, false, None),
        (Some("unix:path=/x/bus"), true, Some("unix:path=/x/bus")),
        (Some("unix:path=/x/bus"), false, Some("unix:path=/x/bus")),
        (Some(""), true, Some("")),
        (Some("tcp:host=h,port=1"), true, Some("tcp:host=h,port=1")),
    ] {
        assert_eq!(
            system_bus(named.map(OsString::from), on_seat),
            expected.map(OsString::from),
            "{named:?}, on the seat: {on_seat}"
        );
    }
    assert!(BusAddress::parse(standard).is_ok(), "koke-dbus takes it");
}

/// Every line of kokewm-core that has a say in whether the standard system bus is asked, by
/// file: one more, or another, is a new way to the machine's logind. Only the TTY mode's start
/// on a real seat (`tty::run`) says that the session is on it: not the TTY app the GPU tests
/// drive with a stand-in for the seat (they call `run_session`), nor the nested and headless
/// backends. So neither they nor any test reach the machine's logind where the environment
/// names no system bus.
#[test]
fn only_the_tty_modes_start_says_the_session_is_on_the_seat() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut lines = Vec::new();
    let mut dirs = vec![src.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).expect("a source directory").flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let file = path
                .strip_prefix(&src)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            if !file.ends_with(".rs") || file == "app/portal/system_bus_tests.rs" {
                continue;
            }
            let text = fs::read_to_string(&path).expect("a source file");
            let says = |l: &&str| l.contains("on_seat") || l.contains("STANDARD_SYSTEM_BUS");
            let code = text.lines().map(str::trim).filter(says);
            lines.extend(
                code.filter(|l| !l.starts_with("//"))
                    .map(|l| (file.clone(), l.to_owned())),
            );
        }
    }
    lines.sort_by(|a, b| a.0.cmp(&b.0));
    let lines: Vec<(&str, &str)> = lines
        .iter()
        .map(|(file, line)| (file.as_str(), line.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (
                "app/portal.rs",
                "const STANDARD_SYSTEM_BUS: &str = \"unix:path=/run/dbus/system_bus_socket\";"
            ),
            (
                "app/portal.rs",
                "pub(crate) fn system_bus(named: Option<OsString>, on_seat: bool) -> Option<OsString> {"
            ),
            (
                "app/portal.rs",
                "named.or_else(|| on_seat.then(|| STANDARD_SYSTEM_BUS.into()))"
            ),
            ("app/runtime.rs", "on_seat: bool,"),
            ("app/runtime.rs", "on_seat: false,"),
            ("app/runtime.rs", "pub(crate) fn on_seat(&mut self) {"),
            ("app/runtime.rs", "self.on_seat = true;"),
            (
                "app/runtime.rs",
                "let system_bus = portal::system_bus(std::env::var_os(SYSTEM_BUS_ENV), self.on_seat);"
            ),
            ("app/tty.rs", "app.runtime.on_seat();"),
        ]
    );
    let (_, run) = include_str!("../tty.rs")
        .split_once("\npub(crate) fn run(")
        .expect("the TTY mode's start");
    let (run, _) = run.split_once("\n}\n").expect("its end");
    assert!(run.contains("app.runtime.on_seat();"), "tty::run says it");
}
