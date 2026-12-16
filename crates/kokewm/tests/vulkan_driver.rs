// SPDX-License-Identifier: GPL-3.0-or-later
//! The built `kokewm --vulkan-driver`, as the session's launcher reads it
//! (`scripts/kokewm-session.sh`; judgment-log 143.4): a line of what it found, then the path
//! of the manifest it chose, if it chose one. What it finds is the host's (kokewm-core's
//! unit tests give it hosts of their own), so only the answer's form is held here: a chosen
//! manifest is an installed file whose name the line starts with, and no choice is said so.

use std::path::Path;
use std::process::{Command, Output};

const KOKEWM: &str = env!("CARGO_BIN_EXE_kokewm");
const FLAG: &str = "--vulkan-driver";

fn run(args: &[&str]) -> Output {
    Command::new(KOKEWM)
        .arg(FLAG)
        .args(args)
        .output()
        .expect("kokewm runs")
}

#[test]
fn the_answer_is_a_line_then_an_installed_manifest_or_nothing() {
    let output = run(&[]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8(output.stdout).expect("UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    match lines[..] {
        [line] => assert!(line.starts_with("left to the loader: "), "{stdout:?}"),
        [line, manifest] => {
            let manifest = Path::new(manifest);
            assert!(manifest.is_absolute() && manifest.is_file(), "{stdout:?}");
            let file = manifest.file_name().unwrap().to_str().unwrap();
            assert!(line.starts_with(&format!("{file} for ")), "{stdout:?}");
        }
        _ => panic!("one or two lines: {stdout:?}"),
    }
}

#[test]
fn another_argument_is_a_usage_error() {
    let output = run(&["--now"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
}
