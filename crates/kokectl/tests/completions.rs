// SPDX-License-Identifier: GPL-3.0-or-later
//! The shells' completion scripts (m6-plan I3) as the shells run them: bash completes through
//! `kokectl __complete`, and zsh reads its script.

use std::path::Path;
use std::process::Command;

/// The directory of the kokectl under test, for the shells' `PATH`.
fn bin_dir() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_kokectl"))
        .parent()
        .expect("kokectl's directory")
}

fn script(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/completions")
        .join(name)
        .display()
        .to_string()
}

/// What bash's completion of kokectl offers with `words` typed, the last being completed.
fn bash_completes(words: &[&str]) -> Vec<String> {
    let line: Vec<String> = words.iter().map(|w| format!("'{w}'")).collect();
    let program = format!(
        "source '{}'\nCOMP_WORDS=(kokectl {})\nCOMP_CWORD={}\n_kokectl\nprintf '%s\\n' \"${{COMPREPLY[@]}}\"\n",
        script("kokectl.bash"),
        line.join(" "),
        words.len()
    );
    let out = Command::new("bash")
        .args(["--norc", "--noprofile", "-c", &program])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin_dir().display()))
        .output()
        .expect("bash runs");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout)
        .expect("UTF-8")
        .lines()
        .filter(|l| !l.is_empty())
        .map(Into::into)
        .collect()
}

#[test]
fn bash_completes_through_kokectl() {
    assert_eq!(bash_completes(&["deb"]), ["debug"]);
    assert_eq!(bash_completes(&["output", "st"]), ["status"]);
    assert_eq!(
        bash_completes(&["completions", ""]),
        ["bash", "zsh", "fish"]
    );
    assert_eq!(bash_completes(&["events", "--kind", "ca"]), ["capture"]);
    // No kokeWM to ask: no output names, the words of the table still.
    assert_eq!(bash_completes(&["output", ""]), ["*", "status", "test"]);
}

#[test]
fn zsh_reads_its_script() {
    if Command::new("zsh").arg("-c").arg("true").output().is_err() {
        eprintln!("no zsh here: its script is not read");
        return;
    }
    let out = Command::new("zsh")
        .args(["-n", &script("_kokectl")])
        .env_clear()
        .output()
        .expect("zsh runs");
    assert!(out.status.success(), "{out:?}");
}
