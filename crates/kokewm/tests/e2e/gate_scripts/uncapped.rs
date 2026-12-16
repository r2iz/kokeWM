// SPDX-License-Identifier: GPL-3.0-or-later
//! `capped.sh` without a systemd user manager (a package's build in a chroot, a container or
//! under `sudo -u`): it runs the command without a memory cap, with a warning, and tells it so
//! (`KOKEWM_CAPPED=none`), so that a script that caps itself (`stage.sh`, `policy-host.sh`,
//! `system-install.sh`, the gates) runs its body once instead of calling `capped.sh` again
//! and again.

use std::fs;

use super::{output, workspace, write_executable};
use crate::artifacts::Artifacts;
use crate::install_session_script::fixture_command;

/// A script that caps itself as the repository's scripts do. It notes each start in
/// `$NOTES/starts` (and gives up at the fourth, so that a loop ends) and each run of its body,
/// with the `KOKEWM_CAPPED` it sees and its arguments, in `$NOTES/body`.
const SELF_CAPPING: &str = r#"#!/usr/bin/env bash
set -euo pipefail
self=$(realpath "${BASH_SOURCE[0]}")
cd "$(dirname "$self")/.."
echo start >>"$NOTES/starts"
(($(wc -l <"$NOTES/starts") <= 3)) || exit 3
[[ -n ${KOKEWM_CAPPED:-} ]] || exec scripts/capped.sh --mem 8G --timeout 15m -- "$self" "$@"
echo "KOKEWM_CAPPED=$KOKEWM_CAPPED $*" >>"$NOTES/body"
"#;

/// With a `systemd-run` that cannot reach a user manager and no `KOKEWM_CAPPED` of the
/// caller's, a self-capping script starts twice (once to cap itself) and runs its body once,
/// told that it runs without a cap.
#[test]
fn a_self_capping_script_runs_its_body_once_without_a_user_manager() {
    let artifacts = Artifacts::new("gate_capped_without_a_manager");
    let root = artifacts.path("repo");
    let bin = artifacts.path("bin");
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::copy(
        workspace().join("scripts/capped.sh"),
        root.join("scripts/capped.sh"),
    )
    .unwrap();
    write_executable(&root.join("scripts/self-capping.sh"), SELF_CAPPING);
    write_executable(
        &bin.join("systemd-run"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >>'{}'\nexit 1\n",
            artifacts.path("systemd-run-calls").display()
        ),
    );
    let mut paths = vec![bin];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));

    let out = output(
        fixture_command(root.join("scripts/self-capping.sh"), &[])
            .arg("an-argument")
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("NOTES", artifacts.dir())
            .current_dir(&root),
    );

    let notes = |name: &str| fs::read_to_string(artifacts.path(name)).unwrap_or_default();
    assert_eq!(
        notes("body"),
        "KOKEWM_CAPPED=none an-argument\n",
        "starts: {:?}, {out:?}",
        notes("starts")
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(notes("starts").lines().count(), 2, "{out:?}");
    assert_eq!(notes("systemd-run-calls"), "--user --scope --quiet true\n");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("running without a memory cap"),
        "{out:?}"
    );
}
