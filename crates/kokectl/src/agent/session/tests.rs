// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;

use super::registry::{SessionId, create_in, live_in};
use super::{Action, Backend, SessionCommand, Spec, app_sandbox, parse};

const ID: &str = "0123456789abcdef0123456789abcdef";

fn words(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn a_session_is_made_as_asked() {
    let made = |args: &[&str]| match parse(&words(args)) {
        Ok(SessionCommand {
            action: Action::Create(spec),
            json,
        }) => (spec, json),
        other => panic!("{other:?}"),
    };
    let plain = Spec {
        backend: Backend::Headless,
        size: (1280, 800),
        scale: "1".into(),
        owned: false,
    };
    assert_eq!(made(&["create", "--headless"]), (plain, false));
    let nested = Spec {
        backend: Backend::Nested,
        size: (640, 480),
        scale: "1.5".into(),
        owned: true,
    };
    let args = [
        "create", "--json", "--nested", "--size", "640x480", "--scale", "1.5", "--owned",
    ];
    assert_eq!(made(&args), (nested, true));
}

#[test]
fn a_launch_keeps_the_programs_arguments() {
    let launch = parse(&words(&["launch", ID, "--", "app", "--json", "--"])).unwrap();
    let id = SessionId::parse(ID).unwrap();
    assert_eq!(
        launch.action,
        Action::Launch(id, words(&["app", "--json", "--"]))
    );
    assert!(!launch.json, "the program's own --json");
}

#[test]
fn a_command_that_is_not_one_is_a_usage_error() {
    for args in [
        &[][..],
        &["create"],
        &["create", "--tty"],
        &["create", "--headless", "--nested"],
        &["create", "--headless", "--headless"],
        &["create", "--headless", "--size", "0x10"],
        &["create", "--headless", "--size", "5000x10"],
        &["create", "--headless", "--size"],
        &["create", "--headless", "--scale", "nan"],
        &["create", "--headless", "--scale", "follow"],
        &["list", ID],
        &["list", "--json", "--json"],
        &["attach"],
        &["attach", "../../../etc"],
        &["close", "0123456789ABCDEF0123456789ABCDEF"],
        &["close", ID, "--", "app"],
        &["launch", ID],
        &["launch", ID, "--"],
        &["launch", ID, "app"],
    ] {
        assert!(parse(&words(args)).is_err(), "{args:?}");
    }
}

fn base(dir: &Path) -> std::path::PathBuf {
    dir.join("sessions")
}

#[test]
fn a_session_lives_as_long_as_its_directory_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let base = base(dir.path());
    let held = create_in(&base).unwrap();
    assert_eq!(live_in(&base).unwrap(), std::slice::from_ref(&held.id));
    assert_eq!(
        fs::metadata(&base).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&held.path).unwrap().permissions().mode() & 0o777,
        0o700
    );

    // A supervisor that was killed leaves its directory, with a lock nobody holds.
    let dead = base.join(ID);
    fs::create_dir(&dead).unwrap();
    fs::write(dead.join("lock"), "").unwrap();
    // Neither is a session's.
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("file"), "").unwrap();
    symlink(&other, base.join(ID.replace('0', "f"))).unwrap();
    fs::create_dir(base.join("notes")).unwrap();

    assert_eq!(live_in(&base).unwrap(), std::slice::from_ref(&held.id));
    assert!(!dead.exists(), "the dead session's directory is cleared");
    assert!(other.join("file").exists(), "a link is not followed");
    assert!(base.join("notes").exists());

    drop(held);
    assert_eq!(live_in(&base).unwrap(), []);
}

#[test]
fn only_so_many_sessions_live_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let base = base(dir.path());
    let mut held: Vec<_> = (0..4).map(|_| create_in(&base).unwrap()).collect();
    assert_eq!(create_in(&base).unwrap_err().code, "limit");
    held.pop();
    create_in(&base).unwrap();
}

#[test]
fn a_shared_or_linked_sessions_directory_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let shared = base(dir.path());
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(create_in(&shared).unwrap_err().code, "start_failed");

    let private = dir.path().join("private");
    fs::create_dir(&private).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    let link = dir.path().join("link");
    symlink(&private, &link).unwrap();
    assert_eq!(create_in(&link).unwrap_err().code, "start_failed");
}

#[test]
fn an_application_is_run_without_a_shell_and_bound_to_one_socket() {
    let argv = words(&["app", "$(touch x)", "--bind"]);
    let command = app_sandbox::command(Path::new("/s/run/wayland-0"), &argv);
    assert_eq!(command.get_program(), "/usr/bin/bwrap");
    let args: Vec<_> = command.get_args().map(|a| a.to_str().unwrap()).collect();
    let end = args.iter().position(|a| *a == "--").unwrap();
    assert_eq!(args[end + 1..], ["app", "$(touch x)", "--bind"]);
    let bound: Vec<_> = args[..end]
        .windows(2)
        .filter(|w| w[0].contains("bind"))
        .map(|w| w[1])
        .collect();
    assert_eq!(bound, ["/usr", "/etc/fonts", "/s/run/wayland-0"]);
}
