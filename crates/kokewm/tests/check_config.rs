// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokewm --check-config`: reads the configuration, starts nothing, and exits 0 if kokeWM
//! can use it, 1 if not. The binary runs with an empty environment but HOME and
//! XDG_CONFIG_HOME in a directory of the test: no display, no session bus, no user's file.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// A home of its own: `home/` and `xdg/` (XDG_CONFIG_HOME), under the test's target dir.
fn home() -> tempfile::TempDir {
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    fs::create_dir(root.path().join("home")).expect("a directory");
    fs::create_dir(root.path().join("xdg")).expect("a directory");
    root
}

fn kokewm(root: &Path, args: &[&str], xdg: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kokewm"));
    command
        .args(args)
        .env_clear()
        .env("HOME", root.join("home"));
    if xdg {
        command.env("XDG_CONFIG_HOME", root.join("xdg"));
    }
    command.output().expect("kokewm ran")
}

fn write(dir: &Path, text: &str) {
    fs::create_dir_all(dir).expect("a directory");
    fs::write(dir.join("config.toml"), text).expect("written");
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("UTF-8")
}

#[test]
fn check_config_exits_0_without_or_with_a_usable_file() {
    let root = home();
    let dir = root.path().join("cfg");
    let run = || {
        kokewm(
            root.path(),
            &["--check-config", "--config-dir", path(&dir)],
            true,
        )
    };

    let none = run();
    assert_eq!(none.status.code(), Some(0), "{none:?}");
    assert!(text(&none.stdout).contains("defaults"), "{none:?}");

    write(
        &dir,
        "[cursor]\nsize = 32\n[bindings]\n\"Mod+Return\" = { spawn = [\"foot\"] }\n",
    );
    let good = run();
    assert_eq!(good.status.code(), Some(0), "{good:?}");
    assert!(good.stderr.is_empty(), "{good:?}");
}

#[test]
fn check_config_exits_1_with_every_problem_on_its_own_line() {
    let root = home();
    let dir = root.path().join("cfg");
    write(
        &dir,
        "[cursor]\nsize = 0\n[power]\ndpms_timeout = \"never\"\n",
    );
    let bad = kokewm(
        root.path(),
        &["--check-config", "--config-dir", path(&dir)],
        true,
    );
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    let lines: Vec<&str> = text(&bad.stderr).lines().collect();
    assert_eq!(lines.len(), 2, "{bad:?}");
    assert!(lines[0].contains("cursor.size"), "{lines:?}");
    assert!(lines[1].contains("power.dpms_timeout"), "{lines:?}");
}

/// kokeWM starts with a profile it cannot use, and shows that output uncorrected.
#[test]
fn check_config_tells_which_color_files_cannot_be_used() {
    let root = home();
    let dir = root.path().join("cfg");
    write(&dir, "");
    let profiles = Path::new(env!("CARGO_MANIFEST_DIR"));
    let good = profiles.join("../koke-correction/tests/profiles/matrix-para.icc");
    fs::copy(good, dir.join("good.icc")).expect("copied");
    fs::write(dir.join("broken.icc"), "no profile").expect("written");
    fs::write(dir.join("curve.cube"), "LUT_1D_SIZE 2\n0 0 0\n1 1 1\n").expect("written");
    let output = |connector: &str, files: &str| {
        format!("[[output]]\nmatch = {{ connector = \"{connector}\" }}\n{files}\n")
    };
    let outputs = [
        output("DP-1", "icc_profile = \"good.icc\""),
        output("DP-2", "icc_profile = \"broken.icc\""),
        output("DP-3", "icc_profile = \"/none.icc\""),
        output("DP-4", "icc_profile = \"good.icc\"\nlut = \"curve.cube\""),
    ];
    fs::write(dir.join("outputs.toml"), outputs.concat()).expect("written");

    let checked = kokewm(
        root.path(),
        &["--check-config", "--config-dir", path(&dir)],
        true,
    );
    assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    let lines: Vec<&str> = text(&checked.stderr).lines().collect();
    let start = |n: usize| {
        format!("kokewm: outputs.toml, [[output]] {n}: its colors will not be corrected: ")
    };
    let (broken, curve) = (dir.join("broken.icc"), dir.join("curve.cube"));
    let expected = [
        format!("{}{}: it is not an ICC profile", start(2), broken.display()),
        format!(
            "{}/none.icc: No such file or directory (os error 2)",
            start(3)
        ),
        format!(
            "{}{}: it has a 1D table, and only a 3D one can be used",
            start(4),
            curve.display()
        ),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn check_config_reads_the_default_directory_of_the_environment() {
    let root = home();
    write(&root.path().join("xdg/kokewm"), "[cursor]\nsize = 0\n");
    let xdg = kokewm(root.path(), &["--check-config"], true);
    assert_eq!(xdg.status.code(), Some(1), "XDG_CONFIG_HOME: {xdg:?}");

    write(&root.path().join("home/.config/kokewm"), "[cursor\n");
    let home = kokewm(root.path(), &["--check-config"], false);
    assert_eq!(home.status.code(), Some(1), "HOME: {home:?}");
    assert!(text(&home.stderr).contains("line 1"), "{home:?}");
}

#[test]
fn check_config_takes_no_session_flags() {
    let root = home();
    let mixed = kokewm(
        root.path(),
        &["--check-config", "--backend", "nested"],
        true,
    );
    assert_eq!(mixed.status.code(), Some(1), "{mixed:?}");
    assert!(
        text(&mixed.stderr).contains("does not apply with --check-config"),
        "{mixed:?}"
    );
}

/// The `[policy]` section `scripts/policy-host.sh` gives a session's configuration when the
/// C# host is published for the tree (M2 W7) is one kokewm takes, also in the form that has
/// the host write its pid first (S6b's s6-policy).
#[test]
fn check_config_takes_the_policy_section_of_the_published_host() {
    let root = home();
    let published = root.path().join("published");
    fs::create_dir(&published).expect("a directory");
    fs::write(published.join("Koke.Policy.Default.dll"), b"").expect("written");
    fs::write(published.join("BUILD"), "tree\n").expect("written");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/policy-host.sh");
    let pid_file = root.path().join("policy.pid");
    for (name, pid_file) in [("cfg", ""), ("cfg-pid", path(&pid_file))] {
        let section = Command::new("bash")
            .arg("-c")
            .arg("source \"$1\" && policy_host_section \"$2\" tree \"$3\"")
            .arg("bash")
            .arg(&script)
            .arg(&published)
            .arg(pid_file)
            .output()
            .expect("bash ran");
        assert_eq!(section.status.code(), Some(0), "{section:?}");
        assert!(text(&section.stdout).contains("[policy]"), "{section:?}");
        let dir = root.path().join(name);
        write(&dir, text(&section.stdout));

        let checked = kokewm(
            root.path(),
            &["--check-config", "--config-dir", path(&dir)],
            true,
        );
        assert_eq!(checked.status.code(), Some(0), "{name}: {checked:?}");
        assert!(checked.stderr.is_empty(), "{name}: {checked:?}");
    }
}

fn path(dir: &Path) -> &str {
    dir.to_str().expect("a UTF-8 path")
}
